<script lang="ts" module>
  const PATHS = {
    plus: 'M12 5v14M5 12h14',
    minus: 'M5 12h14',
    refresh: 'M20 12a8 8 0 1 1-2.34-5.66L20 8.5M20 3.5v5h-5',
    x: 'M6.5 6.5l11 11M17.5 6.5l-11 11',
    chevron: 'M9 6l6 6-6 6',
    play: 'M7 5.5v13l11-6.5z',
    'play-all': 'M4 5.5v13l8-6.5zM13 5.5v13l8-6.5z',
    stop: 'M6.5 6.5h11v11h-11z',
    server: 'M4 5.5h16v5H4zM4 13.5h16v5H4zM7.5 8h.01M7.5 16h.01',
    database: 'M5 6c0-1.66 3.13-3 7-3s7 1.34 7 3-3.13 3-7 3-7-1.34-7-3zM5 6v12c0 1.66 3.13 3 7 3s7-1.34 7-3V6M5 12c0 1.66 3.13 3 7 3s7-1.34 7-3',
    schema: 'M4 6.5h16M4 12h16M4 17.5h10',
    folder: 'M3 7.5A2.5 2.5 0 0 1 5.5 5H9l2 2h7.5A2.5 2.5 0 0 1 21 9.5v7a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 16.5z',
    table: 'M4 5h16v14H4zM4 10h16M4 14.5h16M10 10v9',
    view: 'M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12zM12 9.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5z',
    routine: 'M8 4.5c-2 0-2.5 1-2.5 3v2c0 1.5-1 2.5-2 2.5 1 0 2 1 2 2.5v2c0 2 .5 3 2.5 3M16 4.5c2 0 2.5 1 2.5 3v2c0 1.5 1 2.5 2 2.5-1 0-2 1-2 2.5v2c0 2-.5 3-2.5 3',
    column: 'M6 4.5h12v15H6zM6 9.5h12',
    key: 'M14.5 4a5.5 5.5 0 1 1-4.9 8L4 17.5V20h3v-2h2v-2h2l.6-.6A5.5 5.5 0 0 1 14.5 4zM16 7.5h.01',
    index: 'M5 6h14M5 10h10M5 14h14M5 18h7',
    link: 'M10 14a4 4 0 0 0 5.66 0l3-3a4 4 0 0 0-5.66-5.66l-1 1M14 10a4 4 0 0 0-5.66 0l-3 3a4 4 0 0 0 5.66 5.66l1-1',
    console: 'M4 5h16v14H4zM7.5 9.5l3 2.5-3 2.5M12.5 15h4',
    filter: 'M4 5h16l-6 7.5V19l-4-2v-4.5z',
    check: 'M5 12.5l4.5 4.5L19 7.5',
    undo: 'M9 14L4 9l5-5M4 9h10.5a5.5 5.5 0 0 1 0 11H11',
    eye: 'M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12zM12 9.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5z',
    first: 'M17 6l-6 6 6 6M7 6v12',
    prev: 'M15 6l-6 6 6 6',
    next: 'M9 6l6 6-6 6',
    last: 'M7 6l6 6-6 6M17 6v12',
    edit: 'M4 20h4L19 9l-4-4L4 16zM13.5 6.5l4 4',
    plug: 'M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0zM12 17v4',
    unplug: 'M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0zM12 17v4M3 3l18 18',
    copy: 'M8 8h11v11H8zM5 16V5h11',
    compare: 'M4 4.5h6v15H4zM14 4.5h6v15h-6zM6.5 9h1M6.5 12.5h1M16.5 9h1M16.5 15h1',
    swap: 'M4 8.5h15M15.5 5l3.5 3.5-3.5 3.5M20 15.5H5M8.5 12L5 15.5 8.5 19',
    warning: 'M12 4.5l8.5 15h-17zM12 10v4.5M12 17h.01',
  } as const
  export type IconName = keyof typeof PATHS
</script>

<script lang="ts">
  let { name, size = 16 }: { name: IconName; size?: number } = $props()
</script>

<svg width={size} height={size} viewBox="0 0 24 24" aria-hidden="true"><path d={PATHS[name]} /></svg>

<style>
  svg { display: block; fill: none; stroke: currentColor; stroke-width: 1.75; stroke-linecap: round; stroke-linejoin: round; flex-shrink: 0; }
</style>
