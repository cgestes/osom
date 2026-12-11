# Margin design system

Margin's windows (the notebook, its comments, the Topics window) are built from one set of components in `crates/margin-ui/src/`, styled with Tailwind v4 utilities (`crates/margin-ui/assets/tailwind.in.css`) and Margin's tokens (`crates/margin-ui/assets/theme.css`) compiled by `./scripts/build-css` into `crates/margin-ui/assets/tailwind.css` and embedded via `margin_ui::CSS`. `margin ui` (or `margin --gallery`) opens a window with every component in every state (including a **Light / Dark** theme toggle); `cargo test -p margin-ui ui_gallery_shot -- --ignored` paints light mode to `target/ui-gallery.png`, and `ui_gallery_dark_shot` paints dark mode to `target/ui-gallery-dark.png`.

`margin-ui` uses no other workspace crate. It has the styles of read-only Markdown (`.ui-md`) but does not read Markdown: `MarkdownView` is in `crates/margin-editor/src/reading.rs`. The gallery takes extra sections as children, and the apps that open it (`margin ui`, `margin-web`'s `?gallery`) add a Markdown section.

## Principles

These follow the product principles in `crates/margin-editor/SPEC.md` §1.

1. **Calm paper.** A warm page, thin rules, one accent (pine). No heavy chrome: a control appears where it is used, and quiet actions stay quiet (ghost and link buttons) until hovered.
2. **One source for each look.** A colour, radius, space or type size is a token in `theme.css`. A button, card, row, checkbox or block of Markdown looks the same wherever it appears, because it is the same component.
3. **Markdown reads the same everywhere.** Read-only Markdown (a topic's page, a chat reply, a transcript, a comment) goes through the editor crate's `MarkdownView`, which uses the notebook's reading projection (`margin_projection::reading`) and the editor's table markup.
4. **Features compose; they don't restyle.** Features compose `margin-ui` components and Tailwind v4 utilities using tokens from `tailwind.in.css` / `theme.css`. Hand-written CSS stays limited to low-level editor surface/overlay rules (`editor.css`), data-table geometry (`table.css`), read-only Markdown prose (`ui.css`), debug overlays (`inspector.css`), and browser quirks (`web.css`).

## Tokens (`crates/margin-ui/assets/theme.css`)

Setting `data-theme="dark"` on a root or shell element switches every colour and shadow token below to Margin's warm charcoal dark palette (`tailwind.in.css` maps `@theme inline` colour and shadow utilities to the CSS custom properties in `theme.css`). Blitz, the native renderer, cannot parse `:has()` and drops any rule whose selector list contains it, so the theme's selectors avoid it (`margin-ui`'s `each_theme_paints_its_own_page` paints both themes). On iOS the safe areas around the page show the colour of the views behind it, which follow the theme.

| Group | Tokens | Use |
| --- | --- | --- |
| Surfaces | `--page`, `--rail`, `--surface`, `--wash`, `--pale`, `--qr-surface` | Window background, side rails, cards and fields, quiet fills, the accent's pale fill (hover, your messages); `--qr-surface` stays white behind QR codes in dark mode |
| Ink | `--ink`, `--muted`, `--faint`, `--on-accent`, `--qr-ink` | Text, secondary text, hints and metadata, text on a filled accent; `--qr-ink` stays dark on `--qr-surface` |
| Rules | `--line`, `--line-strong` | Borders and separators; hovered or emphasised borders |
| Accent | `--accent`, `--accent-deep` | Primary actions, links, selection; their hover and pressed state |
| Status | `--ok`, `--info` / `--info-wash`, `--warn` / `--warn-ink` / `--warn-wash` / `--warn-line`, `--alert` / `--alert-wash` / `--alert-line` | Connected, information, needs attention (comment highlights), errors |
| Sources | `--telegram`, `--slack`, `--chat` and their `-wash` | Where a conversation comes from (`ChannelGlyph`) |
| Tile hues | `--hue-{slate,rose,clay,ochre,plum,pine}` and their `-wash` | A topic's mark (`Tile`, `ui::Hue`) |
| Shape | `--radius-s` 4, `--radius` 7, `--radius-l` 10, `--radius-pill` | Badges; buttons and fields; cards; chips |
| Space | `--space-1` … `--space-5` (4, 8, 12, 16, 24) | Gaps and padding |
| Type scale | `--text-display` 34, `--text-phone-title` 28, `--text-title` 20, `--text-phone` 17, `--text-heading` 15, `--text-control` 12.5, `--text-body` 13, `--text-small` 11.5, `--text-label` 10.5, `--text-mono` 11; families `--sans`, `--display`, `--mono`, `--body` | Page titles; a topic's name on a phone; briefs, dialog titles and a phone's section headers; a phone's rows, messages and bars; card headings; buttons; UI text; hints; small caps labels; metadata. On a phone (`data-form="phone"`, `theme.css`) the large sizes step down about two points, as iOS's Small text: `--text-display` 28, `--text-phone-title` 24, `--text-title` 18, `--text-phone` 15, `--text-heading` 14; rows keep 44 px. Each size is also a size-only utility (`text-display`, `text-phone-title`, `text-title`, `text-phone`, `text-heading`, `text-body`, `text-control`, `text-small`, `text-mono`, `text-label`) that combines with any weight, family or line height (`text-small/[1.45]`). |
| Headings | `--font-h1` … `--font-h6` (34 / 24 / 19 / 16.5 / 15 / 13.5, weight 600) with `--track-h1` … `--track-h6` | The editor's title and heading fields **and** every read-only page (`.ui-md`): a page reads the same edited and rendered |
| Prose | `--font-prose` (Rich and read-only pages, 15.5/26), `--font-prose-mono` (Live, 14/25), `--font-source` (Source, code blocks, 13.5/22), `--text-code` | Body text in each mode |
| Interface roles | `--font-ui` (menu items, fields, ghost buttons), `--font-control` (buttons), `--font-hint` (hints, status bar), `--font-label` + `--track-label` (uppercase section labels), `--font-mono-ui` (shortcuts, cell addresses, counts), `--font-title` (a dialog's title) | Every control and its text, through `type-ui`, `type-control`, `type-hint`, `type-label`, `type-mono-ui`, `type-title` |
| Tables | `--font-table`, `--font-table-head`, `--font-table-label`, `--font-table-number`, `--cell-edit`, `--cell-head-edit`; `--ledger-*` in `table.css` derive from the accent ramp | A light header (`--wash`, `--muted` 600 labels, a `--line-strong` rule), rows divided by `--line`, accent only for focus and selection |
| Motion | `animate-push`, `animate-pop` (0.24 s) | A phone's screen coming in from the right (a step forward) or from the left (a step back) |
| Glass | `--glass`, `--glass-line`, `--glass-lens` (`bg-glass-lens`), `--shadow-glass`; utilities `glass`, `float-top`, `float-bottom` | A phone's floating chrome: `glass` is the translucent pane of its tab bar, bar buttons, ask bar and composer, blurred where the renderer draws `backdrop-filter` (Skia on iOS, a browser; the Mac's Vello shows the pane alone, so it reads without the blur); the lens is the selected tab. `float-top` and `float-bottom` place a bar over what scrolls under it, the page fading out beneath and presses on the fade passing through; set `--screen` to the screen's own background (`[--screen:var(--rail)]`). |
| Form | the `phone:` variant | A look for a phone: a window narrower than `sm`, or inside an app laid out for a phone (`data-form="phone"` on its root, which Osom's shell and the editor on a phone set). margin-ui's dialogs, fields, buttons, segments (32 px, 13 px text) and chips (32 px, 14 px text on a phone) take their phone sizes through it, so a screen doesn't restyle them; a field takes its container's type size. |
| Elevation | `--shadow-pop` (popovers), `--shadow-menu`, `--shadow-bar` (the floating toolbar), `--shadow-side` (the comments drawer on narrow windows), `--scrim` (`bg-scrim`, behind a dialog) | Anything above the page |
| Editor | `--toolbar*`, `--selected-text`, `--ink-strong`, `--punct`, `--accent-soft`, `--accent-ring`, `--accent-a08/28` | The format bar, text selection, bold, Markdown punctuation, cell selection, focus rings, resolved comment ink |

## Components

Each is a Dioxus component (or a function) exported from `ui`. Props not listed are optional.

### Actions

| Component | When | API |
| --- | --- | --- |
| `Button` | Any action. `Default` for secondary actions, `Primary` for the one main action of a place (Save, Post, Pair), `Ghost` for quiet toolbar actions (Back, Resolve, Refresh), `Icon` for icon-only buttons (the editor's dock, table menus, toolbars), `Link` for "All →", "Open in editor →" and the status bar's "Edit as text". `Touch` is a finger-sized pale pill for an answer under a phone's row (File in House). `Bare` has no look of its own (menu items, the comment quote). | `Button { label, text?, icon?, badge?, hint?, variant?, class?, id?, tip?, selected?, expanded?, controls?, disabled?, danger?, role?, stop?, keep_focus?, focusable?, onhover?, onclick }`. `label` is the accessible name and, without `text`, `icon` or `badge`, the caption. Enter (on press) and Space (on release) activate it. `stop` keeps the click from the parent; `keep_focus` keeps a press from taking focus from the text; `danger` turns its hover to `--alert`. |
| `Chip` | A filter (Discussions by source) or a quick reply (chat suggestions, "Shorten" in a comment) | `Chip { label, icon?, selected?, id?, stop?, onclick }` |
| `Tag` | A pill naming one thing, with one action at its end: a person who can chat with a bot, and its Remove | `Tag { label, tip?, detail?, action?: Element }`. `tip` shows on hover; `detail` is a quiet fact after the name that stays visible (a Telegram ID). A long label is cut short within its row. |
| `Segmented` | Mutually exclusive modes side by side, or levels of one setting (Off · Read · Read + edit) | `Segmented { label, items: Vec<Segment { id: String, label, tip, selected }>, onselect(index) }` |
| `Disclosure` | A toggle that shows or hides the part below it (Space details, Enter a gateway URL manually). Its chevron points down while open. | `Disclosure { label, expanded, ontoggle, id?, hint?, controls? }` |
| `Tabs` | Views of one place, with counts | `Tabs { items: Vec<TabItem { label, count }>, selected, onselect(index) }` |
| `NavItem` | An entry of a side navigation; with `expanded`, a trailing chevron folds/unfolds its nested entries | `NavItem { label, id?, hint?, leading?, count?: (n, Tone), dot?, selected?, indent?, depth?, expanded?, toggle_id?, ontoggle?, onclick }` |

### Dialogs

| Component | When | API |
| --- | --- | --- |
| `Dialog` | A task over the window: New topic, Link to Telegram, Connection. A `DialogHeader`, a body that scrolls, an optional footer. | `Dialog { id, label, title, crumb?, meta?, width? = "max-w-[520px]", action?: Element, footer?: Element, onclose, children }` |
| `DialogHeader` | The one header of every dialog, page of a dialog and guided task: an optional crumb above the title (`text-faint type-hint`, cut short on one line), the title (`type-title`), an optional meta line saying what the dialog or step is for (`text-muted type-ui`), an action at its end (Close, Cancel, Back), and children across its bottom (a guided task's `Steps`); `px-4 sm:px-5 py-4` on `--surface` above a rule. With `focus` the title takes the focus when it mounts and again each time it changes (a guided task's next step, a dialog's next page), so Escape reaches the handlers around it. On a phone-width window it is a sheet's bar: the title centred at `text-phone`, the meta small under it, the crumb left out, the action at the bar's end. | `DialogHeader { title, crumb?, meta?, title_id?, focus?, action?: Element, children? }`. `title_id` is for the panel's `aria-labelledby`. |
| `DialogFrame` | A dialog that lays out its own panel (Spaces, which switches between a list, a space's settings and the new-space wizard). The backdrop (`bg-scrim`) and the focused panel; Escape and a click outside call `onclose`, and the window's ⌘ and Ctrl shortcuts stop at it. On a phone-width window every dialog is a full-screen sheet with 44 px buttons. | `DialogFrame { id, label, sizing? = "max-w-[520px] max-h-[85vh]", inset? = "p-5", labelledby?, onclose, onescape?, children }` |

### Guided tasks

A task done rarely, where people want guidance (a new space): one decision per step, each step saying what its choice means.

| Component | When | API |
| --- | --- | --- |
| `Wizard` | The panel of a guided task, inside a `DialogFrame`: a `DialogHeader` (crumb, the step's title, what the step is for, an `action` such as Cancel) with the `Steps` in it, a body that scrolls, and a footer with Back at its start and the step's actions at its end (Later, Next). Give the frame one height for every step so the buttons stay put. Each step's title takes the focus, so Escape reaches the caller's handler around it. | `Wizard { id, title, steps: Vec<StepItem>, crumb?, intro?, title_id?, action?: Element, onback?, back_disabled?, actions?: Element, children }`. Back is `{id}-back` and shows only with `onback`. |
| `Steps` | How far along a guided task is: a bar per step, in the accent up to the step shown, grey for an optional step left for later, each step's name under its bar. On a phone-width window only the bars show, so the title or crumb says "Step 2 of 6". | `Steps { label, items: Vec<StepItem> }`; `StepItem::new(label, StepState::{Done, Skipped, Current, Todo})` |
| `Choice` | One of a few exclusive options, as a card with a line saying what choosing it means (start a space empty or from Git). Put the options in a `role="radiogroup"` element. | `Choice { label, selected, hint?, icon?, id?, onclick }` |

### Popovers, menus, toolbars

| Component | When | API |
| --- | --- | --- |
| `Popover` | Any floating surface: a menu, a picker, the link preview card (`.ui-link-card`). Surface, `--line` border, `--radius-l`, `--shadow-pop`. The caller places it (`class` / `style`), or `MenuButton` hangs it from a button. | `Popover { id?, class?, style?, role?, label?, keep_focus? = true, contain? = true, children }`. `keep_focus` keeps the caret in the text; `contain` keeps presses from the page below. |
| `MenuButton` | A button with a popover that hangs from it: a menu, a short list with actions (the status menu, a topic's Telegram chats). The popover opens under the button, or over it when only there is room, its start or end edge on the button's (`align`). It never crosses the window's edges: it moves, narrows to the window less 8 px each side, and scrolls. It takes the focus, so Escape closes it, and so do a press outside and the focus moving out of it, natively and in a browser. Pressing the button leaves the focus where it was, so the button closes an open popover. | `MenuButton { open: Signal<bool>, trigger: Element, width: f64, align? = Align::Start \| Align::End, id?, class?, role?, label?, children }`. The trigger's `onclick` toggles `open`; an item that finishes the task clears it. `id`, `class` (padding, type), `role` and `label` are the popover's. |
| `Menu` | A list of actions (`menu`) or of choices that follow typing (`listbox`, the slash menu) | `Menu { id?, class?, style?, role?, label?, children }` — a `Popover` with `.ui-menu` |
| `MenuItem` | One entry: icon or short badge (`H1`, `↑`), label, an optional mono hint (`#`, `- [ ]`) | `MenuItem { label, id?, icon?, badge?, hint?, active?, selected?, danger?, disabled?, option?, onhover?, onclick }`. `active` is the keyboard highlight (moved by `onhover`), `option` makes it a listbox option. |
| `Combobox` | Searchable choice picker (trigger pill + filter input + scrollable listbox, e.g. code-block language selector). The filter takes the focus as it opens; Escape or a pick closes it and gives the focus back to the pill, unless `return_focus: false` (the code-block language selector returns the caret to the code). | `Combobox { label, value_label, selected, items: Vec<ComboboxItem>, open, ontoggle(bool), onselect(String), onescape?, placeholder?, empty_label?, allow_custom?, max_visible?, tip?, trigger_id?, menu_id?, search_id?, placeholder_id?, class?, menu_class?, return_focus? = true }` |
| `MenuSection` / `MenuSeparator` / `MenuRow` | A small caps heading, a rule between groups, a row of icon buttons (alignment) | `MenuSection { label }`, `MenuSeparator {}`, `MenuRow { children }` |
| `Toolbar` | A row of buttons acting on the selection or the caret. `Dock` (the editor's top bar), `Floating` (dark, over the text: the format bar), `Inline` (quiet, next to the caret: empty-line tools, a table's selection) | `Toolbar { label, id?, class?, style?, look?: ToolbarLook, keep_focus?, contain?, children }`; `ToolbarSep {}` between groups |

### Text entry and checkboxes

| Component | When | API |
| --- | --- | --- |
| `TextField` | A field outside the notebook's text, without a frame (inside a `Composer`, the sidebar search). Blitz draws no placeholder, so it overlays one while empty. Keys stay inside the field. | `TextField { value: Signal<String>, placeholder, multiline?, id?, disabled?, onenter?, onescape? }` |
| `Field` | A text field in a form: a `TextField` in the one framed look, accent while focused, 44 px tall on narrow windows. `mono` for URLs, codes and ids; `secret` for a token or key, shown as dots (Blitz paints password inputs as text, so natively a mask follows the input's scroll). | `Field { value, placeholder?, id?, mono?, multiline?, secret?, disabled?, class? (layout only), onenter?, onescape? }`. A secret field's mask is `{id}-mask`. |
| `Composer` | A message box: field plus send. Holds its own draft, so typing re-renders only it. | `Composer { placeholder, onsend(String), multiline?, send_label?, field_id?, send_id?, onescape?, touch? }`. Without `send_label` the button is an arrow. `touch` is a phone's: a glass capsule at `text-phone` (15 px) with a round send button, grey and disabled until there is something to send. |
| `Checkbox` | The notebook's 15px box (`.marker-face`), anywhere a checkbox is drawn | `Checkbox { checked }` |
| `CheckItem` | A checklist line outside the notebook (procedures, lists, shopping) | `CheckItem { text, checked, tag?, onclick }` |
| `CheckOption` | One choice in a form, with an optional line saying what ticking it allows (a space's Google or Microsoft 365 access, its Telegram bot). A ticked option stays in full ink. | `CheckOption { label, checked, hint?, id?, disabled?, onclick }` |

### Content

| Component | When | API |
| --- | --- | --- |
| `Card` | A surface grouping one kind of content | `Card { class?, id?, onclick?, children }`. With `onclick` the card is a target and shows it on hover. |
| `CardTitle` | A card's small caps heading, with a note or an action at the end | `CardTitle { text, icon?, note?, action?, onaction? }` |
| `Rows` / `Row` | A list of items separated by rules; a list to act on item by item (the groups in Link to Telegram); a list of pages to open, each saying how it stands (a space's connections) | `Row { title, id?, leading?, snippet?, sub?, trailing?, accessory?: Element, action?: Element, onclick?, chevron?, dot?, children }`. With `onclick` the row is a button, and `chevron` says it opens a page of its own; children go under the text. `accessory` is what sits at its end without being a control (a `Badge` saying how the item stands), as on `ListRow`. `action` is a control at the row's end, centred on it (Link, Unlink), for a row without `onclick`. |
| `SubItem` | One fact on a row's `sub` line | `SubItem { text, icon? }` |
| `Message` | One turn of a conversation: the chat panel (`Bubble`), a transcript (`Card`), a comment thread (`Thread`), a phone's chat (`Phone`: no author line, `text-phone` (15 px), the time under the turn with its `actions` beside it) | `Message { author, body, ai?, pending?, failed?, tools?, at?, style?, rich?, children }`. `body` is plain text. A finished message shows `rich` in its place: the body as the caller draws it, `rsx! { MarkdownView { text, compact: true } }` in a chat or a thread. While `pending`, the plain text is shown ("Thinking…" when empty), so a stream is never parsed as Markdown; `failed` shows it as an error. |
| `ToolCall` | One tool an agent called during a turn: its name, how long it took, its arguments, and its output or why it failed. An output longer than 8 lines starts folded under a `Disclosure`. | `ToolCall { name, arguments?, output?: Option<String>, error?, ms? }`. `output: None` means no result came back (a `no result` badge); `error` adds a `failed` badge. `duration(ms)` writes how long something took (`14 ms`, `1.2 s`). |
| `CodeBlock` | Text shown as it is, in mono: code, a prompt, a command, a tool's arguments or output | `CodeBlock { text, id?, nowrap?, compact? }`. Long lines wrap unless `nowrap` (code keeps its lines and scrolls sideways); `compact` is the smaller panel nested in another surface (a `ToolCall`), which scrolls past a few hundred pixels. |
| `Facts` | Facts about one thing, a label and its value on each line: a job's schedule, a run's status | `Facts { rows: Vec<(&'static str, String)>, id? }` |
| `MarkdownView` (in `margin-editor`) | Read-only Markdown | `MarkdownView { text, compact? }`. `page` (default) uses exactly the editor's heading, prose and mark styles, so a topic's README reads like the page in Rich mode; `compact` scales the same roles down for message bodies. Tables use the editor's `.ledger` markup; task boxes are the editor's checkbox. |

### Phone

A phone shows one screen at a time, with its chrome floating over it in glass: the bar's controls over its top, the tabs in a capsule over its bottom, and the page scrolling under both, fading out beneath them. Its lists are inset groups on the grouped background (`--rail`), rows at least 44 px tall at `text-phone`, and a press shows on the row (`active:`), not on hover. The bars stack over the page, so a press on them never reaches a row scrolled under them.

| Component | When | API |
| --- | --- | --- |
| `NavBar` | The bar over a phone screen's top, with no background of its own: the way back (a round glass chevron, a `BarButton` named "Back to …"), or a sheet's `leading` action (Cancel), the title centred (with a `subtitle` such as who answers a chat), actions at its end (Done, Create; Osom's space and its `⌄`). The ends share what the title leaves: an end wider than its share keeps its width and the title moves over, cut short, never under it. Leave `title` empty under a `LargeTitle`. A screen floats it over its content (`float-top`); a sheet (`Sheet`) puts it on top of its own. | `NavBar { title?, subtitle?, id?, back_label?, onback?, leading?: Element, actions?: Element }`. The back button is `{id}-back`. |
| `Sheet` | A phone's task over the screen, filling it: its `NavBar` on top (Cancel or a way back, the title, Done or Create) and what it holds scrolling under it on `--rail`. A `DialogFrame`, so it takes the focus, Escape closes it and the window's shortcuts stop at it. | `Sheet { id, label, title, onclose, leading?: Element, back_label?, onback?, actions?: Element, children }`. Its bar is `{id}-bar`, its back button `{id}-bar-back`. |
| `LargeTitle` | A screen's title as its first line, scrolling with it, with an `eyebrow` above (today's date). With `onclick` it opens a choice (the space) and a chevron says so. | `LargeTitle { title, eyebrow?, id?, onclick? }` |
| `BarButton` | A 44 px glass button in a phone bar: round with an icon (`+`) or a mark (a space's initial), or a capsule with a word (Cancel; the bar's `primary` action, Done or Create, filled with the accent while it can be done), cut short past 9 rem, and with `icon` the icon after it (the space shown, `⌄`) | `BarButton { label, id?, icon?, mark?, text?, primary?, disabled?, onclick }` |
| `TabBar` | A phone's tabs, a glass capsule floating over the bottom of the screen: an icon over a label, the selected one in the accent on a lens, a count on its icon. The shell floats it over the screen (`float-bottom`). | `TabBar { label, items: Vec<TabBarItem { id, label, icon, selected, badge }>, onselect(index) }` |
| `GroupedBody` | What a phone page holds, scrolling on `--rail`: its `ListSection`s edge to edge, and anything else (a banner, a disclosure) inset by 16 px to line up with their rows, 16 px apart. For a dialog's body on a phone, where a `Sheet` would give its own. | `GroupedBody { id?, children }` |
| `ListSection` / `ListRow` | An inset group with an optional header (and its See all), its rows, divided by rules that start where their text starts, and an optional footer. A row: a leading mark, the title, a `subtitle`, a `trailing` word, an unread `dot`, a tick when it is the one `checked` in a list of choices, an `accessory`, and a chevron when it opens something; `children` go under the text (answers), or are the row alone with an empty `title` (a line of Markdown: Today's key dates). | `ListSection { title?, id?, action_label?, action_id?, onaction?, footer?, children }`, `ListRow { title, id?, leading?, subtitle?, wrap?, trailing?, dot?, checked?, accessory?, tone?, chevron? = true, onclick?, children }` |
| `ActionTile` | One of a row of big buttons under a screen's title: a place's main actions (Note, Page, Chat, Telegram) | `ActionTile { label, icon, id?, disabled?, onclick }` |
| `AskBar` | A glass capsule that reads like a field ("Ask about Mazda…") and opens the conversation, where the real field is; the screen floats it over its bottom, above the tab bar | `AskBar { label, id?, onclick }` |

### Marks

| Component | When | API |
| --- | --- | --- |
| `Icon` / `icon()` | Every glyph: the editor's tools and the Topics marks | `Icon::X.draw()` (14px, in buttons), `icon(Icon::X)` (16px `svg.i`), `Icon::X.svg(class)`; `Icon::ALL`, `Icon::for_channel` |
| `Tile` | A topic's mark: an icon on a tinted square | `Tile { icon, hue: Hue, size?: Small \| Medium \| Large }` |
| `Badge` | A count, a kind (`PDF`), an id (`Q1`), the agent's name | `Badge { text, tone?: Tone }` |
| `QrCode` | A link to open on a phone (BotFather, a bot's Start or invite link), drawn as ink squares on a white panel with a quiet margin | `QrCode { text, label, size? = 136 }` |
| `Banner` | A message across a place: an error, a note, an offer ("This link also opens in the Osom app") | `Banner { text, tone?, id?, actions?: Element }` (`Alert` is announced). `actions` are the buttons that answer it; they wrap under the text when narrow. |
| `DateBox` | A calendar entry's date | `DateBox { top, day }`; `dates::chip(iso, today)` gives both |
| `ChannelGlyph` | Where a conversation comes from (the app maps its sources onto `Channel`) | `ChannelGlyph { channel }` |
| `Avatar` | Who wrote a comment | `Avatar { ai?, initial? }` (used by `Message` in thread style) |

`Hue` (`Slate`, `Rose`, `Clay`, `Ochre`, `Plum`, `Pine`) and `Tone` (`Neutral`, `Accent`, `Ok`, `Info`, `Warn`, `Alert`) map to the tokens above.

## Where they are used

| Component | Used by |
| --- | --- |
| `Button` | Editor dock (insert table, undo, redo, comments, debug, restart), `PageBar` (Save), status bar ("Edit as text" / "Keep literal"), table header and row menu buttons, the table selection bar (Clear, Del rows, Del cols), the Split preview's add/delete edges, the inspector's Save report, comments pane (close, jump, resolve, delete, apply, undo, ask again, cancel), Topics (the title bar's Back and Forward, SilverBullet, New note, Reminder, Back, Refresh, Approve/Deny, Pair, inbox filing, "Open in editor →", a transcript's "Open in Telegram", a topic's Telegram button and its chats' Open, Send test and Unlink) |
| `Menu` / `MenuItem` / `MenuSeparator` / `MenuRow` | Slash menu (listbox), block menu, table column menu (alignment row + actions), table row menu |
| `Popover` | Inside `MenuButton` and `Combobox`; the link preview card |
| `MenuButton` | The status menu; a topic's Telegram menu, with a `MenuSection` heading, its chats as `Rows`, **Link Telegram…** as a `MenuItem`, and **Reminders go to** as `MenuItem` options in a `listbox`, the chosen one with a check |
| `Toolbar` / `ToolbarSep` | Format bar (`Floating`), empty-line tools and a table's selection bar (`Inline`) |
| `Chip` | Topics (Discussions filter, chat quick replies), comments (quick requests) |
| `Tag` | The people who can chat with a space's Telegram bot |
| `Dialog` / `DialogFrame` / `DialogHeader` | New topic, Link to Telegram, Connection (`Dialog`); Spaces (`DialogFrame`), with a `DialogHeader` on each of its pages: the list, a space's settings and each of their connection pages (Telegram, Google, Microsoft 365), the Telegram bot guide and, through `Wizard`, the new-space wizard |
| `Wizard` / `Steps` / `Choice` | The new-space wizard (Spaces → New space…): its steps, Start empty or Import from Git, and Google or Microsoft 365 on its Accounts step; `Steps` alone above the Telegram bot guide it opens |
| `Segmented` | Editor mode bar (Rich · Live · Source), comments filter (Open · Resolved · All), chat scope, Google permissions per service, Osom appearance (System · Light · Dark), Gallery theme (Light · Dark) |
| `Disclosure` | Manual gateway URL, space details, Telegram token instructions, a new space's own id and agents |
| `Tabs` | Topic page |
| `NavItem` | Topics sidebar (Today, Inbox, topics, sub-topics) |
| `TextField` | Topics search; inside every `Field` and `Composer` |
| `Field` | New topic, space creation and editing, pairing codes, the gateway URL, Telegram identity, bot tokens, Google client JSON and a Microsoft app registration, a topic's note search |
| `Composer` | Topics chat (`touch` on a phone), new comment, comment reply |
| `Checkbox` | Inside `CheckItem`; its `.marker-face` look is also the editor's own checkbox |
| `CheckItem` | Topics procedures, lists, Today's shopping |
| `CheckOption` | A space's Google or Microsoft 365 access, in the new-space wizard and Space settings |
| `Combobox` | A code block's language; in Space settings, the chat a space's reminders go to by default |
| `Card` / `CardTitle` | Topics overview, tabs, Today, inbox, docs grid; each comment thread (`Card`) |
| `Row` / `Rows` / `SubItem` | Topics agenda, discussions, questions, docs, notes, procedures, inbox; a space's connections in Space settings, each with a badge as its `accessory` and a chevron to its page; a space's Google or Microsoft 365 permissions, one row per service; the groups in Link to Telegram, each with its Link or Unlink as the row's `action`; the chats in a topic's Telegram menu |
| `Message` | Topics chat panel, transcripts, comment threads, the phone's chat (`Phone`) |
| `ToolCall` | The steps of a turn in the space's Dashboard (a run, a conversation) |
| `NavBar`, `LargeTitle`, `BarButton`, `TabBar`, `ListSection`, `ListRow`, `ActionTile`, `AskBar`, `Sheet` | Osom on a phone (`crates/osom/src/phone/`): Today, Topics, a topic and its sections, the Inbox, Chats, a chat, Settings, the space, new-note, New Topic and Connection sheets (`Sheet`), Margin's vault notes on a phone; on a phone also Manage spaces and first-time setup, where `GroupedBody` holds the spaces and a space's connections. `NavBar` and `BarButton` also top the editor on a phone (`Host::phone`: a page's bar with Save, the comments sheet with Done) |
| `CodeBlock` | A topic's Code tab (`nowrap`), a job's prompt and a run's output on the Dashboard, a `ToolCall`'s arguments and output (`compact`) |
| `Facts` | A job and a run on the Dashboard |
| `MarkdownView` | Topic overview page, Today's key dates; chat replies, transcripts and comment bodies (as a `Message`'s `rich` body) |
| `Icon` | Everywhere |
| `Tile`, `DateBox`, `ChannelGlyph` | Topics |
| `Badge` | Topics (counts, doc kinds, question ids), comments (open count, agent name), an account permission's state (Granted, Turned off, Not granted) |
| `QrCode` | The Telegram bot guide on Mac and web |
| `Banner` | Topics errors, comment file errors, tool approvals, opening a link in the app, recovering a gateway's earlier data |

Still custom: the block drag handle (`⋮⋮`), whose press starts a drag rather than a click, and the inspector overlay's layout (a debugging tool). Everything else in the editor's chrome is built from these components.

## Rules

- Features compose `ui::` components and Tailwind v4 utilities. No per-feature CSS files for chrome, cards, rows, or layout; rebuild `crates/margin-ui/assets/tailwind.css` with `./scripts/build-css` whenever adding new utility classes.
- A new look is a new variant or component in `crates/margin-ui/src/`, styled with Tailwind v4 utilities, shown in the gallery, and listed here.
- Colours, radii, spacing and type sizes come from `theme.css` and `@theme` in `tailwind.in.css`; add a token rather than a raw literal.
- `ui.css` holds only base resets, shared icon/checkbox marks, and `.ui-md` read-only Markdown prose rules inside `@layer components`. The editor's bare `button` and `nav` rules are scoped under `.notebook` inside `@layer base`, so they never outrank Tailwind utilities (`@layer utilities`).
