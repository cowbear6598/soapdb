//! Connection strings, in the two shapes people paste:
//! - ADO.NET / ODBC: `Server=tcp:host\INST,1433;Database=db;User Id=sa;Password=...;Encrypt=True`
//! - JDBC (what Rider / DataGrip show): `jdbc:sqlserver://host\INST:1433;databaseName=db;user=sa;password=...`

use std::iter::Peekable;
use std::str::Chars;

use serde::Serialize;

use crate::profile::host_and_instance;
use crate::{Encryption, Error, Profile, Result};

#[derive(Debug, PartialEq, Serialize)]
pub struct Parsed {
    pub profile: Profile,
    /// None when the string has no password, so that a saved one is kept.
    pub password: Option<String>,
}

/// The string decides every connection setting: what it leaves out goes back to its default
/// instead of keeping `base`'s value. `base` supplies what a string can't hold (id, name, colour...).
pub fn parse(text: &str, base: &Profile) -> Result<Parsed> {
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    let jdbc = ["jdbc:sqlserver://", "sqlserver://"].iter().find(|p| lower.starts_with(**p)).map(|p| p.len());
    // In JDBC the server comes first, without a key; it may be left out in favour of serverName.
    let (mut server, body) = match jdbc {
        Some(prefix) => {
            let (server, props) = text[prefix..].split_once(';').unwrap_or((&text[prefix..], ""));
            (Some(server.to_string()).filter(|s| !s.trim().is_empty()), props)
        }
        None => (None, text),
    };

    let mut profile = Profile {
        host: String::new(),
        port: None,
        user: String::new(),
        database: None,
        encryption: Encryption::default(),
        trust_server_certificate: false,
        ..base.clone()
    };
    let mut password = None;
    let mut instance = None;
    let mut port = None;

    for (key, value) in pairs(body, jdbc.is_some())? {
        let name: String = key.to_lowercase().chars().filter(|c| !c.is_whitespace() && *c != '_').collect();
        match name.as_str() {
            "server" | "datasource" | "address" | "addr" | "networkaddress" | "servername" => server = Some(value),
            "instancename" => instance = Some(value).filter(|v| !v.is_empty()),
            "port" | "portnumber" if !value.is_empty() => port = Some(port_number(&value)?),
            "database" | "initialcatalog" | "databasename" => profile.database = Some(value).filter(|v| !v.is_empty()),
            "userid" | "uid" | "user" | "username" => profile.user = value,
            "password" | "pwd" => password = Some(value),
            "encrypt" => {
                profile.encryption = match value.to_lowercase().as_str() {
                    "notsupported" => Encryption::NotSupported,
                    "mandatory" | "strict" => Encryption::Required,
                    "optional" => Encryption::Off,
                    _ if boolean(&key, &value)? => Encryption::Required,
                    _ => Encryption::Off,
                }
            }
            "trustservercertificate" => profile.trust_server_certificate = boolean(&key, &value)?,
            "integratedsecurity" | "trustedconnection" if value.eq_ignore_ascii_case("sspi") || boolean(&key, &value)? => {
                return Err(unsupported(&key, &value));
            }
            "authentication" if !["sqlpassword", "sql password", "notspecified", ""].contains(&value.to_lowercase().as_str()) => {
                return Err(unsupported(&key, &value));
            }
            _ => {}
        }
    }

    let Some(server) = server else {
        return Err(Error::Invalid(
            "connection string: no server (expected Server=...;Database=...;User Id=...;Password=... or jdbc:sqlserver://host:port;...)"
                .into(),
        ));
    };
    let (host, server_port) = server_spec(&server)?;
    profile.host = match (host_and_instance(&host), instance) {
        ((name, None), Some(instance)) => format!("{name}\\{instance}"),
        _ => host,
    };
    profile.port = port.or(server_port);
    Ok(Parsed { profile, password })
}

/// The ADO.NET form, which `parse` reads back to the same settings.
/// `password`: None leaves it out, as for a saved one, which stays in the keychain.
pub fn format(profile: &Profile, password: Option<&str>) -> String {
    let host = profile.host.trim();
    let mut parts = vec![("Server", profile.port.map_or(host.to_string(), |p| format!("{host},{p}")))];
    if let Some(db) = profile.database.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        parts.push(("Database", db.to_string()));
    }
    parts.push(("User Id", profile.user.trim().to_string()));
    if let Some(p) = password {
        parts.push(("Password", p.to_string()));
    }
    match profile.encryption {
        Encryption::On => {}
        Encryption::Required => parts.push(("Encrypt", "True".into())),
        Encryption::Off => parts.push(("Encrypt", "False".into())),
        // Not an ADO.NET value: it has none for a server without TLS.
        Encryption::NotSupported => parts.push(("Encrypt", "NotSupported".into())),
    }
    if profile.trust_server_certificate {
        parts.push(("TrustServerCertificate", "True".into()));
    }
    let quoted =
        |v: &str| if v.contains([';', '"', '\'']) || v != v.trim() { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.to_string() };
    parts.iter().map(|(k, v)| format!("{k}={}", quoted(v))).collect::<Vec<_>>().join(";")
}

/// `key=value` pairs separated by `;`. A value may be quoted with `'` or `"` (doubled to escape),
/// and in JDBC with `{}` (`}}` to escape), so that it can hold a `;`.
fn pairs(text: &str, braces: bool) -> Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    loop {
        while chars.next_if(|c| c.is_whitespace() || *c == ';').is_some() {}
        if chars.peek().is_none() {
            return Ok(out);
        }
        let mut key = String::new();
        let mut has_value = false;
        for c in chars.by_ref() {
            match c {
                '=' => {
                    has_value = true;
                    break;
                }
                ';' => break,
                c => key.push(c),
            }
        }
        let key = key.trim().to_string();
        if !has_value {
            return Err(Error::Invalid(format!("connection string: \"{key}\" has no value (expected key=value)")));
        }
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        let close = match chars.peek() {
            Some(&q @ ('"' | '\'')) => Some(q),
            Some('{') if braces => Some('}'),
            _ => None,
        };
        let value = match close {
            Some(close) => quoted_value(&mut chars, close)
                .ok_or_else(|| Error::Invalid(format!("connection string: the value of \"{key}\" is missing its closing {close}")))?,
            None => {
                let mut value = String::new();
                while let Some(c) = chars.next_if(|c| *c != ';') {
                    value.push(c);
                }
                value.trim().to_string()
            }
        };
        out.push((key, value));
    }
}

/// Reads from the opening quote to the `;` after the closing one. None if it never closes.
fn quoted_value(chars: &mut Peekable<Chars>, close: char) -> Option<String> {
    chars.next();
    let mut value = String::new();
    loop {
        let c = chars.next()?;
        if c != close {
            value.push(c);
        } else if chars.next_if_eq(&close).is_some() {
            value.push(close);
        } else {
            break;
        }
    }
    // Anything between the closing quote and the next `;` is noise.
    while chars.next_if(|c| *c != ';').is_some() {}
    Some(value)
}

/// `tcp:host\INSTANCE,1433` (ADO.NET) or `host\INSTANCE:1433` (JDBC) into `host\INSTANCE` and the port.
fn server_spec(text: &str) -> Result<(String, Option<u16>)> {
    let mut host = text.trim();
    if host.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("tcp:")) {
        host = &host[4..];
    }
    let mut port = None;
    if let Some((h, p)) = host.rsplit_once(',') {
        port = Some(port_number(p)?);
        host = h;
    } else if let Some((h, p)) = host.rsplit_once(':') {
        let p = p.trim();
        // Not an IPv6 address: one colon, digits after it.
        if !h.contains(':') && !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) {
            port = Some(port_number(p)?);
            host = h;
        }
    }
    let (name, instance) = host_and_instance(host);
    let name = if name == "." || name.eq_ignore_ascii_case("(local)") { "localhost" } else { name };
    if name.is_empty() {
        return Err(Error::Invalid("connection string: the server name is empty".into()));
    }
    Ok((instance.map_or(name.to_string(), |i| format!("{name}\\{i}")), port))
}

fn port_number(text: &str) -> Result<u16> {
    match text.trim().parse::<u16>() {
        Ok(p) if p > 0 => Ok(p),
        _ => Err(Error::Invalid(format!("connection string: \"{}\" is not a port number", text.trim()))),
    }
}

fn boolean(key: &str, value: &str) -> Result<bool> {
    match value.to_lowercase().as_str() {
        "true" | "yes" | "1" => Ok(true),
        "false" | "no" | "0" => Ok(false),
        _ => Err(Error::Invalid(format!("connection string: {key}={value} should be true or false"))),
    }
}

fn unsupported(key: &str, value: &str) -> Error {
    Error::Invalid(format!("connection string: {key}={value} isn't supported, only SQL logins are: use User Id and Password instead"))
}
