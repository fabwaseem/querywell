# Querywell design

A precision instrument for people who read data all day. Compact, monospaced data, crisp
1 px rules and almost no colour. Colour means one of two things: which connection you are
in, or what type a value has.

## Signature: the spine

A 30 px spine runs down the left window edge, title bar included. Every open connection is
one segment in its own colour with its name set vertically, like binders on a shelf. The
active one is filled. Production adds diagonal hatching and the word PROD; read-only adds a
lock. The active colour also draws a 2 px rule over the active tab, so the eye can always
answer "where will this run?" without reading.

## Palette

Tokens live in `src/styles/tokens.css`. The two themes are tuned separately.

| Token | Dark (blue-black) | Light (cool white) | Use |
| --- | --- | --- | --- |
| `ground` | `#090d13` | `#e9eef3` | title bar, spine well, gaps |
| `surface` | `#0d121a` | `#f6f8fb` | panels, toolbars |
| `sheet` | `#101722` | `#ffffff` | editor, grid, fields |
| `raised` | `#172130` | `#ffffff` | menus, dialogs |
| `line` / `line-strong` | `#1d2735` / `#324155` | `#d8e0e9` / `#aebccb` | 1 px rules |
| `ink` / `muted` / `faint` | `#dbe3ed` / `#97a6b8` / `#7e8ea2` | `#131c27` / `#4b5b6e` / `#5f6f82` | text |
| `focus` | `#a9cdf2` | `#1c5d9c` | focus ring, selection edge |

There is no brand accent. The primary button is ink on ground, reversed.

Type hints: numbers blue, dates sand, booleans rose, JSON green, UUID and binary grey.
Text stays ink, NULL is faint italic. Pending edits are amber, new rows green, deleted rows
red with a strike, so state never depends on colour alone.

Connection colours: red, orange, amber, green, teal, blue, violet, graphite.

## Type

- Interface: **IBM Plex Sans** variable at 88% width, 13 px, weight 450 for text and controls,
  500 for column headers and 600 for titles and the primary button. Its engineered shapes suit an
  instrument, and the narrow width buys room for long table names. Titles are set 0.5% tighter.
- The CSS `font:` shorthand resets the width, so every rule that uses it sets `font-stretch` again.
- Data and SQL: **Commit Mono**, 12.5 px, slashed zero, tabular by nature.
- Both are SIL Open Font License 1.1 and bundled through `@fontsource`.
- Sizes: 11, 12, 13, 15, 20. Sentence case everywhere.

## Space and shape

4 px grid. Controls 28 px, title bar 36 px, tab strip 32 px, grid rows 24 px, status bar
24 px. Radius 2 px on controls, 4 px on menus and dialogs, nothing on panels. Panels meet at
1 px rules; there are no cards.

## Motion

Menus 120 ms, dialogs 160 ms, spine fill 180 ms, all ease-out. Tabs, grid movement, sorting
and anything else done from the keyboard change at once. `prefers-reduced-motion` removes
the rest.

## Behaviour rules

- Say what will run, where, before it runs. Edits are staged and their exact SQL is shown.
- NULL and empty text never look the same.
- Numbers are shown exactly as the database wrote them.
- An error names the problem and the next step; the server's own words sit underneath.
- A review shows what changes, old value struck and new value beside it, then the SQL.
- A button that asks a server for something answers at once, and can be cancelled while it waits.
- Completion marks each kind with a letter: C column, T table, V view, F function, K keyword, J join, S schema.
- Faint text steps up to muted on a selected background, so it never drops below 4.5 to 1.
- A change made with SQL is shown as a table for each database table, linked ones included. The counts of old to new values come first, because a wrong group stands out there and not in a list of rows.
- What cannot be shown or undone says so, with the reason, before it runs.
- State never rests on colour alone. In Windows contrast themes it gets a line or a system colour.
- The whole window scales from 90% to 150%.
