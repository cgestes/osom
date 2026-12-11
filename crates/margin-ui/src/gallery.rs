//! `margin ui`: every component of the design system in each variant and
//! state, on the real fonts and tokens. The living reference for
//! `docs/design-system.md`.
use super::*;
use crate::prelude::*;

const ROW: &str = "flex flex-wrap items-center gap-2";
/// Responsive multi-column grid used by gallery sections (including host sections).
pub const GRID: &str = "flex flex-wrap items-start gap-4 [&>*]:flex-[1_1_360px] [&>*]:min-w-0";

/// One titled group of samples.
pub fn section(title: &str, children: Element) -> Element {
    rsx! {
        section { class: "flex flex-col gap-3",
            h2 { class: "m-0 text-faint type-label uppercase", "{title}" }
            div { class: "flex flex-col gap-3", {children} }
        }
    }
}

/// The gallery window. Children are sections the host adds for what it
/// builds from these components (`section`): they go before the icons.
#[component]
pub fn Gallery(#[props(default)] initial_dark: bool, children: Element) -> Element {
    let noop = move |_| {};
    let mut dark = use_signal(move || initial_dark);
    let text = use_signal(String::new);
    let filled = use_signal(|| "Front-left sensor failing".to_string());
    let mut tab = use_signal(|| 1usize);
    let mut segment = use_signal(|| 1usize);
    let mut choice = use_signal(|| 0usize);
    let mut checked = use_signal(|| true);
    let url = use_signal(|| "https://osom.tailnet.ts.net".to_string());
    let about = use_signal(String::new);
    let mut dialog_open = use_signal(|| false);
    let mut sheet_open = use_signal(|| false);
    let token = use_signal(|| "123456:ABC-secret".to_string());
    let mut details_open = use_signal(|| false);
    let mut house_open = use_signal(|| true);
    let mut people_open = use_signal(|| false);
    let mut combo_open = use_signal(|| false);
    let mut menu_open = use_signal(|| false);
    let mut combo_lang = use_signal(|| "rust".to_string());
    let combo_items = vec![
        ComboboxItem { value: String::new(), label: "Plain text".into(), hint: None, keywords: vec!["plain".into()], id: None },
        ComboboxItem { value: "rust".into(), label: "Rust".into(), hint: Some("rust".into()), keywords: vec!["rs".into()], id: None },
        ComboboxItem { value: "ts".into(), label: "TypeScript".into(), hint: Some("ts".into()), keywords: vec!["typescript".into()], id: None },
        ComboboxItem { value: "python".into(), label: "Python".into(), hint: Some("python".into()), keywords: vec!["py".into()], id: None },
    ];
    let combo_label = combo_items
        .iter()
        .find(|i| i.value == *combo_lang.read())
        .map_or_else(|| combo_lang.read().clone(), |i| i.label.clone());
    let segments = ["Rich", "Live", "Source"]
        .iter()
        .enumerate()
        .map(|(i, l)| Segment { id: ["g-rich", "g-live", "g-source"][i].into(), label: l, tip: None, selected: i == segment() })
        .collect::<Vec<_>>();
    let theme_segments = vec![
        Segment { id: "g-theme-light".into(), label: "Light", tip: None, selected: !dark() },
        Segment { id: "g-theme-dark".into(), label: "Dark", tip: None, selected: dark() },
    ];
    let theme_attr = if dark() { "dark" } else { "light" };
    rsx! {
        style { "{CSS}" }
        typefaces::FontFaces {}
        main {
            "data-theme": theme_attr,
            class: "flex flex-col gap-6 min-h-screen px-8 pt-6 pb-12 bg-page text-ink type-ui leading-[1.45]",
            div { class: "flex items-center justify-between gap-4 flex-wrap",
                h1 { class: "m-0 type-h1", "Margin design system" }
                Segmented { label: "Theme", items: theme_segments, onselect: move |i| dark.set(i == 1) }
            }
            p { class: "m-0 text-muted", "Tokens from assets/theme.css and Tailwind v4 utilities compiled into margin_ui::CSS. Features compose these components; they add layout only." }
            {section("Buttons", rsx! {
                div { class: ROW,
                    for (v, name) in [(Variant::Default, "Default"), (Variant::Primary, "Primary"), (Variant::Ghost, "Ghost"), (Variant::Link, "Link →")] {
                        Button { label: name.to_string(), variant: v, onclick: noop }
                    }
                    Button { label: "SilverBullet", icon: Icon::Open, text: "SilverBullet".to_string(), onclick: noop }
                    Button { label: "Reminder", icon: Icon::Calendar, text: "Reminder".to_string(), variant: Variant::Primary, onclick: noop }
                    Button { label: "Undo", icon: Icon::Undo, variant: Variant::Icon, onclick: noop }
                    Button { label: "Comments", icon: Icon::Comment, variant: Variant::Icon, selected: Some(true), onclick: noop }
                    Button { label: "Save", variant: Variant::Primary, disabled: true, onclick: noop }
                    Button { label: "Disabled", disabled: true, onclick: noop }
                }
            })}
            {section("Chips, segmented switch, tabs", rsx! {
                div { class: ROW,
                    Chip { label: "All", selected: true, onclick: noop }
                    Chip { label: "Telegram", icon: Icon::Telegram, onclick: noop }
                    Chip { label: "Slack", icon: Icon::Slack, onclick: noop }
                    Chip { label: "Summarize this week", onclick: noop }
                }
                div { class: ROW,
                    Tag { label: "Telegram · Car club", tip: "-1001234567890".to_string(),
                        action: rsx! { Button { label: "Unlink Car club", text: "Unlink", variant: Variant::Ghost, onclick: noop } } }
                    Tag { label: "Sam Kim (@sam_k)", detail: "ID 4242".to_string(),
                        action: rsx! { Button { label: "Remove Sam Kim (@sam_k)", text: "Remove", variant: Variant::Ghost, onclick: noop } } }
                    Tag { label: "No action" }
                    QrCode { text: "https://t.me/BotFather?text=%2Fnewbot", label: "QR code that opens BotFather", size: 96 }
                }
                div { class: ROW,
                    Segmented { label: "Markdown view", items: segments, onselect: move |i| segment.set(i) }
                }
                Tabs { items: vec![
                        TabItem { label: "Overview".into(), count: 0 },
                        TabItem { label: "Discussions".into(), count: 3 },
                        TabItem { label: "Calendar".into(), count: 1 },
                        TabItem { label: "Docs".into(), count: 2 },
                    ], selected: tab(), onselect: move |i| tab.set(i) }
            })}
            {section("Text entry and checkboxes", rsx! {
                div { class: GRID,
                    TextField { value: text, placeholder: "Search topics" }
                    TextField { value: filled, placeholder: "Quote" }
                    Composer { placeholder: "Ask about Car…", onsend: move |_| {} }
                    Composer { placeholder: "Streaming reply…", busy: true, onstop: move |_| {}, onsend: move |_| {} }
                    Composer { placeholder: "Comment or ask the agent to edit…", send_label: "Post".to_string(), onsend: move |_| {} }
                }
                div { class: GRID,
                    Field { value: text, placeholder: "Topic name" }
                    Field { value: url, placeholder: "https://osom.tailnet.ts.net", mono: true }
                    Field { value: about, placeholder: "What it is about (optional)", multiline: true }
                    Field { value: token, secret: true }
                    Field { value: url, mono: true, disabled: true }
                }
                div { class: "flex flex-col max-w-[360px]",
                    Disclosure { label: "Space details", hint: "Name and archive".to_string(), expanded: details_open(),
                        ontoggle: move |_| details_open.toggle() }
                    if details_open() {
                        div { class: "pl-6 py-2 text-muted", "What the disclosure shows." }
                    }
                }
                div { class: ROW,
                    Checkbox { checked: false }
                    Checkbox { checked: true }
                    CheckItem { text: "Ripe mangoes", checked: checked(), onclick: move |_| checked.toggle() }
                    CheckItem { text: "Fresh basil", checked: true, tag: "Nikki".to_string(), onclick: noop }
                }
                div { class: "flex flex-col max-w-[360px]",
                    CheckOption { label: "Google Drive", checked: checked(), onclick: move |_| checked.toggle() }
                    CheckOption { label: "Create and edit Docs", hint: "Any document this Google account can edit.".to_string(), checked: false, onclick: noop }
                }
            })}
            {section("Cards and rows", rsx! {
                div { class: GRID,
                    div { class: "flex flex-col gap-0.5 !flex-[0_0_220px] p-2.5 rounded-lg bg-rail",
                        NavItem { label: "Today", leading: icon(Icon::Calendar), count: (4, Tone::Accent), selected: true, onclick: noop }
                        NavItem { label: "Unfiled", leading: icon(Icon::Inbox), count: (3, Tone::Alert), onclick: noop }
                        NavItem {
                            label: "House",
                            hint: "Plumber · Thu",
                            leading: rsx! { Tile { icon: Icon::Home, hue: Hue::Clay } },
                            dot: true,
                            expanded: Some(house_open()),
                            ontoggle: move |_| house_open.toggle(),
                            onclick: noop,
                        }
                        if house_open() {
                            NavItem { label: "Hot water", hint: "chauffe-eau", indent: true, leading: rsx! { Tile { icon: Icon::Drop, hue: Hue::Clay } }, onclick: noop }
                        }
                        NavItem {
                            label: "People",
                            leading: rsx! { Tile { icon: Icon::Users, hue: Hue::Plum } },
                            count: (!people_open()).then_some((6, Tone::Neutral)),
                            expanded: Some(people_open()),
                            ontoggle: move |_| people_open.toggle(),
                            onclick: noop,
                        }
                        if people_open() {
                            NavItem { label: "Alex", indent: true, leading: rsx! { Tile { icon: Icon::Person, hue: Hue::Plum } }, onclick: noop }
                        }
                    }
                    Card {
                        CardTitle { text: "Next up", icon: Icon::Calendar, action: "All 3 →".to_string(), onaction: move |_| {} }
                        Rows {
                            Row { title: "Book the contrôle technique", leading: rsx! { DateBox { top: "MAR", day: "25" } },
                                sub: rsx! { SubItem { icon: Icon::Repeat, text: "repeats" } SubItem { icon: Icon::Arrow, text: "Telegram car group" } } }
                            Row { title: "Borland Lodge: check the payment", leading: rsx! { DateBox { top: "THU", day: "26" } },
                                trailing: "wedding-q2".to_string() }
                        }
                    }
                    Card {
                        CardTitle { text: "Recent discussions", icon: Icon::Chat, note: "memory · topic:car".to_string() }
                        Rows {
                            Row { title: "its a mazda 3 - dt-868-mz", leading: rsx! { ChannelGlyph { channel: Channel::Slack } },
                                snippet: "agent: Got it. The reminders will keep pinging…".to_string(),
                                sub: rsx! { SubItem { text: "Slack · #car" } SubItem { text: "36 msgs" } }, trailing: "13 h".to_string(), onclick: move |_| {} }
                            Row { title: "Telegram car group", leading: rsx! { ChannelGlyph { channel: Channel::Telegram } }, dot: true,
                                snippet: "agent: Gmail access works now.".to_string(), trailing: "7 h".to_string(), onclick: move |_| {} }
                            Row { title: "maintenance.md", leading: rsx! { Badge { text: "MD", tone: Tone::Accent } }, snippet: "Car · 4 KB".to_string() }
                        }
                    }
                    Card {
                        CardTitle { text: "Rows that open a page" }
                        Rows {
                            Row { title: "Telegram", leading: rsx! { Tile { icon: Icon::Telegram, hue: Hue::Slate } },
                                snippet: "@family_osom_bot".to_string(), accessory: rsx! { Badge { text: "Connected", tone: Tone::Ok } },
                                chevron: true, onclick: move |_| {} }
                            Row { title: "Microsoft 365", leading: rsx! { Tile { icon: Icon::Inbox, hue: Hue::Slate } },
                                snippet: "Outlook mail, Outlook calendar".to_string(), accessory: rsx! { Badge { text: "Not connected" } },
                                chevron: true, onclick: move |_| {} }
                        }
                    }
                    Card {
                        CardTitle { text: "Rows with an action", icon: Icon::Telegram }
                        Rows {
                            Row { title: "Car family", leading: rsx! { ChannelGlyph { channel: Channel::Telegram } },
                                sub: rsx! { SubItem { icon: Icon::Check, text: "Linked here" } SubItem { text: "2 h ago" } },
                                action: rsx! { Button { label: "Unlink Car family", text: "Unlink", variant: Variant::Ghost, danger: true, onclick: noop } } }
                            Row { title: "Wedding planning", leading: rsx! { ChannelGlyph { channel: Channel::Telegram } },
                                sub: rsx! { SubItem { icon: Icon::Folder, text: "Wedding" } SubItem { text: "3 days ago" } },
                                action: rsx! { Button { label: "Link Wedding planning", text: "Link", onclick: noop } } }
                        }
                    }
                }
            })}
            {section("Marks", rsx! {
                div { class: ROW,
                    for hue in Hue::ALL { Tile { icon: Icon::Car, hue } }
                    Tile { icon: Icon::Home, hue: Hue::Clay, size: TileSize::Large }
                    Tile { icon: Icon::Heart, hue: Hue::Plum, size: TileSize::Small }
                    ChannelGlyph { channel: Channel::Telegram }
                    ChannelGlyph { channel: Channel::Slack }
                    ChannelGlyph { channel: Channel::Chat }
                    Avatar { ai: true }
                    Avatar { initial: "Y" }
                    DateBox { top: "THU", day: "26" }
                }
                div { class: ROW,
                    for tone in Tone::ALL { Badge { text: tone.class().to_string(), tone } }
                    Badge { text: "Q1", tone: Tone::Accent }
                    Badge { text: "PDF", tone: Tone::Alert }
                }
                div { class: GRID,
                    Banner { text: "SilverBullet: HTTP 502", tone: Tone::Alert }
                    Banner { text: "Comment file saved with the page.", tone: Tone::Info }
                    Banner { text: "This link also opens in the Osom app.", tone: Tone::Info,
                        actions: rsx! {
                            Button { label: "Open in Osom", variant: Variant::Primary, onclick: noop }
                            Button { label: "Not now", variant: Variant::Ghost, onclick: noop }
                        } }
                }
            })}
            {section("Messages", rsx! {
                div { class: GRID,
                    div { class: "flex flex-col gap-3 p-3 border border-solid border-line rounded-lg bg-surface",
                        Message { author: "you", body: "Is 60 °C the right setpoint?", at: "09:14".to_string() }
                        Message { author: "luc", ai: true, body: "Yes, keep it at 60 °C or above; see house/systems.md.", at: "09:14".to_string(), tools: vec!["file_read".to_string()] }
                        Message { author: "luc", ai: true, pending: true, body: "" }
                        Message { author: "luc", ai: true, failed: true, body: "luc couldn’t answer: the connection closed" }
                    }
                    div { class: "flex flex-col gap-3 p-3 border border-solid border-line rounded-lg bg-surface",
                        Message { author: "you", body: "Shorten this to a few words.", style: MessageStyle::Thread }
                        Message { author: "scribe", ai: true, body: "The rest of the bullet gives the context, so the lead-in only names the part.", style: MessageStyle::Thread, tools: vec!["file_read".to_string()] }
                        Message { author: "scribe", ai: true, pending: true, body: "The rest of the bullet gives", style: MessageStyle::Thread }
                        Message { author: "agent", ai: true, body: "A transcript turn on its own card.", at: "2026-11-24 14:56".to_string(), style: MessageStyle::Card }
                    }
                    div { class: "flex flex-col gap-3 p-3 border border-solid border-line rounded-lg bg-surface",
                        ToolCall { name: "file_read", arguments: "{{\n  \"path\": \"house/systems.md\"\n}}", ms: Some(14),
                            output: Some("1: # Systems\n2: Boiler set to 60 °C".to_string()) }
                        ToolCall { name: "shell", arguments: "git push", ms: Some(1250), output: Some(String::new()),
                            error: Some("Command not allowed: git".to_string()) }
                        ToolCall { name: "web_search", arguments: "{{\n  \"query\": \"WOF renewal NZ\"\n}}",
                            output: Some((1..=12).map(|i| format!("{i}. result")).collect::<Vec<_>>().join("\n")) }
                        ToolCall { name: "file_edit", arguments: "{{\n  \"path\": \"car/reminders.md\"\n}}" }
                    }
                }
            })}
            {section("Phone", rsx! {
                div { class: "flex flex-wrap items-start gap-4",
                    div { class: "flex flex-col w-[390px] max-w-full overflow-hidden border border-solid border-line rounded-[24px] bg-rail",
                        NavBar { back_label: "Topics".to_string(), onback: move |_| {},
                            actions: rsx! {
                                BarButton { label: "New topic", icon: Icon::Plus, onclick: move |_| {} }
                                BarButton { label: "Spaces and settings", text: "Personal", icon: Icon::ChevronDown, onclick: move |_| {} }
                            } }
                        LargeTitle { eyebrow: "Monday 30 November", title: "Today" }
                        div { class: "flex gap-2 mx-4 mt-2",
                            ActionTile { label: "Note", icon: Icon::Pencil, onclick: move |_| {} }
                            ActionTile { label: "Page", icon: Icon::File, onclick: move |_| {} }
                            ActionTile { label: "Chat", icon: Icon::Chat, onclick: move |_| {} }
                            ActionTile { label: "Telegram", icon: Icon::Telegram, disabled: true, onclick: move |_| {} }
                        }
                        ListSection { title: "Coming up", action_label: "See all", onaction: move |_| {},
                            ListRow { title: "Book contrôle technique", subtitle: "Mazda · Telegram car group", leading: rsx! { DateBox { top: "WED", day: "3" } }, onclick: move |_| {} }
                            ListRow { title: "Car group", subtitle: "Garage says Thursday works", trailing: "2 h", dot: true, leading: rsx! { ChannelGlyph { channel: Channel::Telegram } }, onclick: move |_| {} }
                            ListRow { title: "Wash the car", chevron: false, leading: rsx! { Checkbox { checked: true } }, onclick: move |_| {} }
                        }
                        ListSection { footer: "The answer under a row is a Touch button.",
                            ListRow { title: "Can you check when the plumber said he’d come back?", wrap: true, subtitle: "Telegram · Home · 2 h ago",
                                leading: rsx! { ChannelGlyph { channel: Channel::Telegram } },
                                div { class: "flex gap-2 mt-2.5",
                                    Button { label: "File in House", variant: Variant::Touch, onclick: noop }
                                    Button { label: "Read", variant: Variant::Touch, onclick: noop }
                                }
                            }
                            ListRow { title: "Refresh now", tone: Tone::Accent, chevron: false, onclick: move |_| {} }
                        }
                        div { class: "h-4" }
                        AskBar { label: "Ask about Mazda…", onclick: move |_| {} }
                        TabBar { label: "Sample tabs", onselect: move |_| {},
                            items: vec![
                                TabBarItem { id: "g-tab-today".into(), label: "Today", icon: Icon::Calendar, selected: true, badge: 0 },
                                TabBarItem { id: "g-tab-topics".into(), label: "Topics", icon: Icon::Folder, selected: false, badge: 1 },
                                TabBarItem { id: "g-tab-chat".into(), label: "Chat", icon: Icon::Chat, selected: false, badge: 0 },
                            ] }
                    }
                    div { class: "flex flex-col gap-3 w-[390px] max-w-full p-4 border border-solid border-line rounded-[24px] bg-page",
                        Button { label: "Open a sheet", onclick: move |_| sheet_open.set(true) }
                        NavBar { title: "Mazda", subtitle: "personal", back_label: "Chats".to_string(), onback: move |_| {} }
                        Message { author: "you", body: "What did the garage quote?", at: "08:10".to_string(), style: MessageStyle::Phone }
                        Message { author: "luc", ai: true, body: "$420 for the 60,000 km service. You said to wait until January.", at: "08:10".to_string(), style: MessageStyle::Phone }
                        Composer { placeholder: "Ask about Mazda…", multiline: true, touch: true, onsend: move |_| {} }
                    }
                    div { class: "flex flex-col h-[360px] w-[390px] max-w-full overflow-hidden border border-solid border-line rounded-[24px]",
                        GroupedBody {
                            Banner { text: "Telegram and Slack may still use the agent’s earlier tools.", tone: Tone::Warn }
                            ListSection { title: "Connections",
                                ListRow { title: "Telegram", subtitle: "@family_osom_bot", leading: rsx! { Tile { icon: Icon::Telegram, hue: Hue::Slate } },
                                    accessory: rsx! { Badge { text: "Connected", tone: Tone::Ok } }, onclick: move |_| {} }
                                ListRow { title: "Microsoft 365", subtitle: "Outlook mail, Outlook calendar", leading: rsx! { Tile { icon: Icon::Inbox, hue: Hue::Slate } },
                                    accessory: rsx! { Badge { text: "Not connected" } }, onclick: move |_| {} }
                            }
                            p { class: "m-0 text-small text-muted", "What isn't a list sits inset, in line with the rows." }
                        }
                    }
                }
            })}
            if sheet_open() {
                Sheet { id: "gallery-sheet", label: "Spaces", title: "Spaces", onclose: move |_| sheet_open.set(false),
                    actions: rsx! { BarButton { label: "Done", text: "Done", primary: true, onclick: move |_| sheet_open.set(false) } },
                    ListSection { footer: "Each space has its own topics, agent and chats.",
                        ListRow { title: "Family", subtitle: "@family", chevron: false, onclick: move |_| {} }
                        ListRow { title: "Personal", subtitle: "@personal", chevron: false, checked: true, onclick: move |_| {} }
                    }
                }
            }
            {section("Facts and code", rsx! {
                div { class: GRID,
                    Card {
                        Facts { rows: vec![("When", "35 10 * * * · Europe/Paris".to_string()), ("Next", "2026-12-03 10:35".to_string()), ("Posts to", "telegram.home → -1001".to_string())] }
                    }
                    CodeBlock { text: "You are family, sending today's reminders.\n   - `space/car/reminders.md`: `wof`, `tyres`" }
                    CodeBlock { text: "fn main() {{\n    println!(\"a line of code keeps its length and scrolls sideways\");\n}}", nowrap: true }
                }
            })}
            {section("Dialogs", rsx! {
                div { class: ROW,
                    Button { label: "Open a dialog", onclick: move |_| dialog_open.set(true) }
                }
                div { class: "flex flex-col max-w-[520px] border border-solid border-line rounded-lg bg-page overflow-hidden",
                    DialogHeader { crumb: "Osom · Isolation", title: "Spaces",
                        meta: "Each space has its own folder, agent and review agent.",
                        action: rsx! { Button { label: "Close spaces", icon: Icon::Close, variant: Variant::Icon, onclick: noop } } }
                }
                if dialog_open() {
                    Dialog { id: "gallery-dialog", label: "New topic", crumb: "Personal", title: "New topic",
                        meta: "A folder and its README in the space.",
                        onclose: move |_| dialog_open.set(false),
                        footer: rsx! {
                            span {}
                            Button { label: "Create", variant: Variant::Primary, onclick: move |_| dialog_open.set(false) }
                        },
                        Field { value: text, placeholder: "Topic name" }
                    }
                }
            })}
            {section("Guided tasks", rsx! {
                div { class: GRID,
                    Steps { label: "New space steps", items: vec![
                        StepItem::new("Start", StepState::Done),
                        StepItem::new("Name", StepState::Done),
                        StepItem::new("Create", StepState::Done),
                        StepItem::new("Telegram", StepState::Skipped),
                        StepItem::new("Google", StepState::Current),
                        StepItem::new("Done", StepState::Todo),
                    ] }
                    div { role: "radiogroup", aria_label: "How the space starts", class: "flex flex-col gap-2",
                        Choice { label: "Start empty", icon: Icon::Folder, selected: choice() == 0, hint: "A new folder with a README.".to_string(), onclick: move |_| choice.set(0) }
                        Choice { label: "Import from Git", icon: Icon::ArrowDown, selected: choice() == 1, hint: "Clone a repository of Markdown notes.".to_string(), onclick: move |_| choice.set(1) }
                    }
                }
                div { class: "flex flex-col h-[340px] max-w-[520px] border border-solid border-line rounded-lg bg-page overflow-hidden",
                    Wizard { id: "gallery-wizard", crumb: "New space · Step 2 of 6", title: "Name the space",
                        intro: "The name shows in the space switcher. You can change it later.",
                        steps: vec![
                            StepItem::new("Start", StepState::Done),
                            StepItem::new("Name", StepState::Current),
                            StepItem::new("Create", StepState::Todo),
                            StepItem::new("Telegram", StepState::Todo),
                            StepItem::new("Google", StepState::Todo),
                            StepItem::new("Done", StepState::Todo),
                        ],
                        action: rsx! { Button { label: "Cancel", variant: Variant::Ghost, onclick: noop } },
                        onback: move |_| {},
                        actions: rsx! { Button { label: "Next", icon: Icon::Arrow, text: "Next".to_string(), variant: Variant::Primary, class: "flex-row-reverse", onclick: noop } },
                        Field { value: text, placeholder: "Family, Climbing, Project A" }
                    }
                }
            })}
            {section("Menus, popovers, toolbars", rsx! {
                div { class: "flex flex-wrap items-start gap-4 [&>*]:flex-[0_1_220px] [&>*]:min-w-0",
                    Menu { label: "Column menu",
                        MenuSection { label: "Column B" }
                        MenuRow {
                            Button { label: "Align left", icon: Icon::AlignLeft, variant: Variant::Icon, selected: Some(true), onclick: noop }
                            Button { label: "Align center", icon: Icon::AlignCenter, variant: Variant::Icon, onclick: noop }
                            Button { label: "Align right", icon: Icon::AlignRight, variant: Variant::Icon, onclick: noop }
                        }
                        MenuSeparator {}
                        MenuItem { label: "Move left", badge: "←", disabled: true, onclick: noop }
                        MenuItem { label: "Move right", badge: "→", active: true, onclick: noop }
                        MenuItem { label: "Insert right", badge: "+", onclick: noop }
                        MenuSeparator {}
                        MenuItem { label: "Delete column", badge: "×", danger: true, onclick: noop }
                    }
                    Menu { label: "Insert block", role: "listbox",
                        MenuItem { label: "Heading 1", badge: "H1", hint: "#", option: true, active: true, onclick: noop }
                        MenuItem { label: "Checklist", icon: Icon::Task, hint: "- [ ]", option: true, onclick: noop }
                        MenuItem { label: "Table", icon: Icon::Table, hint: "| |", option: true, onclick: noop }
                    }
                    Popover { label: "Popover",
                        div { class: "max-w-[200px] p-2 text-muted", "A popover holds any small surface: a picker, a preview, a confirmation." }
                    }
                    Combobox {
                        label: "Code language",
                        value_label: combo_label,
                        selected: combo_lang(),
                        items: combo_items,
                        open: combo_open(),
                        placeholder: "Search language…".to_owned(),
                        allow_custom: true,
                        ontoggle: move |next| combo_open.set(next),
                        onselect: move |val| {
                            combo_lang.set(val);
                            combo_open.set(false);
                        },
                    }
                }
                div { class: ROW,
                    MenuButton {
                        open: menu_open,
                        id: "g-menu-button",
                        width: 260.0,
                        label: "Telegram chats",
                        trigger: rsx! {
                            Button { label: "Telegram chats", text: "Telegram", icon: Icon::Telegram, hint: "2", variant: Variant::Ghost,
                                selected: Some(menu_open()), expanded: Some(menu_open()), onclick: move |_| menu_open.toggle() }
                        },
                        MenuSection { label: "Telegram chats" }
                        MenuItem { label: "Open Car group", icon: Icon::Open, onclick: move |_| menu_open.set(false) }
                        MenuItem { label: "Send a test", icon: Icon::Send, onclick: move |_| menu_open.set(false) }
                        MenuSeparator {}
                        MenuItem { label: "Link Telegram…", icon: Icon::Plus, onclick: move |_| menu_open.set(false) }
                    }
                    span { class: "text-muted", "A menu button: its popover hangs under it, or over it near the window's bottom, and stays on screen." }
                }
                div { class: ROW,
                    Toolbar { label: "Dock", look: ToolbarLook::Dock,
                        Button { label: "Insert table", icon: Icon::Table, variant: Variant::Icon, onclick: noop }
                        ToolbarSep {}
                        Button { label: "Undo", icon: Icon::Undo, variant: Variant::Icon, onclick: noop }
                        Button { label: "Redo", icon: Icon::Redo, variant: Variant::Icon, disabled: true, onclick: noop }
                    }
                    Toolbar { label: "Format", look: ToolbarLook::Floating,
                        Button { label: "Bold", icon: Icon::Bold, variant: Variant::Icon, selected: Some(true), onclick: noop }
                        Button { label: "Italic", icon: Icon::Italic, variant: Variant::Icon, onclick: noop }
                        Button { label: "Code", icon: Icon::Code, variant: Variant::Icon, onclick: noop }
                        Button { label: "Link", icon: Icon::Link, variant: Variant::Icon, onclick: noop }
                        ToolbarSep {}
                        Button { label: "Comment", icon: Icon::Comment, text: "Comment", variant: Variant::Ghost, onclick: noop }
                    }
                    Toolbar { label: "Insert", look: ToolbarLook::Inline,
                        Button { label: "Heading 1", text: "H1", variant: Variant::Icon, onclick: noop }
                        Button { label: "Heading 2", text: "H2", variant: Variant::Icon, onclick: noop }
                        ToolbarSep {}
                        Button { label: "Checklist", icon: Icon::Task, variant: Variant::Icon, onclick: noop }
                        Button { label: "Quote", icon: Icon::Quote, variant: Variant::Icon, onclick: noop }
                        Button { label: "Table", icon: Icon::Table, variant: Variant::Icon, onclick: noop }
                    }
                }
            })}
            {children}
            {section("Icons", rsx! {
                div { class: "flex flex-wrap gap-2 text-ink",
                    for i in Icon::ALL { span { class: "flex items-center justify-center w-8 h-8 border border-solid border-line rounded-md bg-surface", title: "{i:?}", {icon(i)} } }
                }
            })}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_gallery(initial_dark: bool, filename: &str) {
        use blitz_dom::Document;
        use blitz_traits::shell::Viewport;
        use dioxus_native::DioxusDocument;
        let config = dioxus_native::DocumentConfig {
            font_ctx: Some(crate::typefaces::fonts()),
            viewport: Some(Viewport { window_size: (1180, 2600), ..Default::default() }),
            ..Default::default()
        };
        let mut doc = DioxusDocument::new(
            VirtualDom::new_with_props(
                |dark: bool| rsx! { Gallery { initial_dark: dark } },
                initial_dark,
            ),
            config,
        );
        doc.initial_build();
        for _ in 0..6 {
            doc.poll(None);
            doc.inner.borrow_mut().resolve_at_frame_time();
        }
        let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("crates/<name> sits two levels below the workspace").join("target");
        crate::testing::write_png(&doc, target.join(filename));
    }

    /// Paint the gallery to `target/ui-gallery.png`: this crate's components,
    /// without the sections a host adds (`margin ui` shows those too).
    /// `cargo test -p margin-ui ui_gallery_shot -- --ignored`
    #[test]
    #[ignore = "writes a screenshot"]
    fn ui_gallery_shot() {
        render_gallery(false, "ui-gallery.png");
    }

    /// Paint the gallery in dark mode to `target/ui-gallery-dark.png`.
    /// `cargo test -p margin-ui ui_gallery_dark_shot -- --ignored`
    #[test]
    #[ignore = "writes a screenshot"]
    fn ui_gallery_dark_shot() {
        render_gallery(true, "ui-gallery-dark.png");
    }
}
