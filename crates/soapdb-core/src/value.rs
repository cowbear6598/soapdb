//! Turns SQL Server values into display text that also converts back exactly
//! (see `edit::convert_expr`), so a grid cell can be used to find its row again.

use std::fmt::Write;

use chrono::{Duration, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use serde::Serialize;
use tiberius::{ColumnData, ColumnType, FromSql};

/// None is SQL NULL.
pub type Cell = Option<String>;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ResultColumn {
    pub name: String,
    /// A SQL Server type name such as `int` or `nvarchar`; the exact length isn't in the result metadata.
    pub type_name: String,
    /// Right-align in the grid.
    pub numeric: bool,
}

impl ResultColumn {
    pub fn from_column(c: &tiberius::Column) -> Self {
        let (type_name, numeric) = type_name(c.column_type());
        Self { name: c.name().to_string(), type_name: type_name.into(), numeric }
    }
}

fn type_name(t: ColumnType) -> (&'static str, bool) {
    use ColumnType::*;
    match t {
        Null => ("null", false),
        Bit | Bitn => ("bit", false),
        Int1 => ("tinyint", true),
        Int2 => ("smallint", true),
        Int4 => ("int", true),
        Int8 => ("bigint", true),
        Intn => ("int", true),
        Float4 => ("real", true),
        Float8 | Floatn => ("float", true),
        Money | Money4 => ("money", true),
        Decimaln | Numericn => ("decimal", true),
        Datetime | Datetimen => ("datetime", false),
        Datetime4 => ("smalldatetime", false),
        Daten => ("date", false),
        Timen => ("time", false),
        Datetime2 => ("datetime2", false),
        DatetimeOffsetn => ("datetimeoffset", false),
        Guid => ("uniqueidentifier", false),
        BigVarBin | BigBinary | Image => ("varbinary", false),
        BigVarChar | BigChar | Text => ("varchar", false),
        NVarchar | NChar | NText => ("nvarchar", false),
        Xml => ("xml", false),
        Udt => ("udt", false),
        SSVariant => ("sql_variant", false),
    }
}

pub fn cell(data: &ColumnData<'static>) -> Cell {
    use ColumnData::*;
    match data {
        U8(v) => v.map(|v| v.to_string()),
        I16(v) => v.map(|v| v.to_string()),
        I32(v) => v.map(|v| v.to_string()),
        I64(v) => v.map(|v| v.to_string()),
        F32(v) => v.map(|v| v.to_string()),
        F64(v) => v.map(|v| v.to_string()),
        Bit(v) => v.map(|v| if v { "1" } else { "0" }.to_string()),
        String(v) => v.as_ref().map(|v| v.to_string()),
        Guid(v) => v.map(|v| v.to_string().to_uppercase()),
        Binary(v) => v.as_ref().map(|b| hex(b)),
        Numeric(v) => v.map(|v| v.to_string()),
        Xml(v) => v.as_ref().map(|v| v.to_string()),
        DateTime(v) => v.map(legacy_datetime),
        SmallDateTime(_) => via(data, |dt: NaiveDateTime| dt.format("%Y-%m-%d %H:%M:%S").to_string()),
        Date(_) => via(data, |d: NaiveDate| d.format("%Y-%m-%d").to_string()),
        Time(v) => {
            let scale = v.map_or(0, |t| t.scale());
            via(data, |t: NaiveTime| with_fraction(t.format("%H:%M:%S").to_string(), t.nanosecond(), scale))
        }
        DateTime2(v) => {
            let scale = v.map_or(0, |dt| dt.time().scale());
            via(data, |dt: NaiveDateTime| with_fraction(dt.format("%Y-%m-%d %H:%M:%S").to_string(), dt.nanosecond(), scale))
        }
        // Shown in the value's own offset, like SSMS.
        DateTimeOffset(v) => {
            let scale = v.map_or(0, |dto| dto.datetime2().time().scale());
            via(data, |dt: chrono::DateTime<FixedOffset>| {
                let s = with_fraction(dt.format("%Y-%m-%d %H:%M:%S").to_string(), dt.nanosecond(), scale);
                format!("{s} {}", dt.format("%:z"))
            })
        }
    }
}

/// Converts through tiberius' own chrono support.
fn via<'a, T: FromSql<'a>>(data: &'a ColumnData<'static>, f: impl FnOnce(T) -> String) -> Cell {
    match T::from_sql(data) {
        Ok(v) => v.map(f),
        Err(e) => Some(format!("<{e}>")),
    }
}

pub fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(2 + b.len() * 2);
    s.push_str("0x");
    for byte in b {
        let _ = write!(s, "{byte:02X}");
    }
    s
}

/// `datetime` counts 1/300 s ticks. tiberius truncates them to milliseconds;
/// SQL Server rounds (299 ticks shows as .997, not .996), so this does too.
fn legacy_datetime(dt: tiberius::time::DateTime) -> String {
    let base = NaiveDate::from_ymd_opt(1900, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap();
    let ms = (dt.seconds_fragments() as i64 * 20 + 3) / 6;
    let value = base + Duration::days(dt.days() as i64) + Duration::milliseconds(ms);
    value.format("%Y-%m-%d %H:%M:%S%.3f").to_string()
}

/// Exactly `scale` fractional digits, as the column declares.
fn with_fraction(mut s: String, nanos: u32, scale: u8) -> String {
    let scale = scale.min(7) as usize;
    if scale > 0 {
        s.push('.');
        s.push_str(&format!("{nanos:09}")[..scale]);
    }
    s
}
