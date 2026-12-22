//! Small stroke icons drawn on a 24px grid. They inherit `currentColor`.

use dioxus::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Overview,
    List,
    Target,
    Settings,
    Plus,
    Minus,
    ChevronLeft,
    ChevronRight,
    Close,
    Trash,
    Pencil,
    Sun,
    Moon,
    Monitor,
    Alert,
    AlertOctagon,
    Check,
    Search,
    Sparkle,
    Table,
    Chart,
    Card,
    PiggyBank,
    Eye,
    EyeOff,
    Lock,
    Flag,
    Repeat,
    Wallet,
    Grid,
    More,
    ArrowDown,
    ArrowUp,
    Calendar,
    Refresh,
    Pie,
    Phone,
    Exchange,
    Import,
    Trend,
}

impl Icon {
    fn paths(self) -> &'static [&'static str] {
        match self {
            Icon::Overview => &["M3 13h4v8H3z", "M10 9h4v12h-4z", "M17 4h4v17h-4z"],
            Icon::List => &[
                "M8 6h13",
                "M8 12h13",
                "M8 18h13",
                "M3.5 6h.01",
                "M3.5 12h.01",
                "M3.5 18h.01",
            ],
            Icon::Target => &[
                "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18z",
                "M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8z",
                "M12 12h.01",
            ],
            Icon::Settings => &[
                "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z",
                "M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z",
            ],
            Icon::Plus => &["M12 5v14", "M5 12h14"],
            Icon::Minus => &["M5 12h14"],
            Icon::ChevronLeft => &["M15 18l-6-6 6-6"],
            Icon::ChevronRight => &["M9 18l6-6-6-6"],
            Icon::Close => &["M18 6L6 18", "M6 6l12 12"],
            Icon::Trash => &[
                "M3 6h18",
                "M8 6V4h8v2",
                "M19 6l-1 14H6L5 6",
                "M10 11v6",
                "M14 11v6",
            ],
            Icon::More => &[
                "M4 12a1.2 1.2 0 1 0 2.4 0a1.2 1.2 0 1 0 -2.4 0",
                "M10.8 12a1.2 1.2 0 1 0 2.4 0a1.2 1.2 0 1 0 -2.4 0",
                "M17.6 12a1.2 1.2 0 1 0 2.4 0a1.2 1.2 0 1 0 -2.4 0",
            ],
            Icon::Pencil => &["M12 20h9", "M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4z"],
            Icon::Sun => &[
                "M12 17a5 5 0 1 0 0-10 5 5 0 0 0 0 10z",
                "M12 1v2",
                "M12 21v2",
                "M4.2 4.2l1.4 1.4",
                "M18.4 18.4l1.4 1.4",
                "M1 12h2",
                "M21 12h2",
                "M4.2 19.8l1.4-1.4",
                "M18.4 5.6l1.4-1.4",
            ],
            Icon::Moon => &["M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z"],
            Icon::Monitor => &["M3 4h18v12H3z", "M8 20h8", "M12 16v4"],
            Icon::Alert => &[
                "M10.3 3.9L1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z",
                "M12 9v4",
                "M12 17h.01",
            ],
            Icon::AlertOctagon => &[
                "M7.9 2h8.2L22 7.9v8.2L16.1 22H7.9L2 16.1V7.9z",
                "M12 8v4",
                "M12 16h.01",
            ],
            Icon::Check => &["M20 6L9 17l-5-5"],
            Icon::Search => &["M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16z", "M21 21l-4.3-4.3"],
            Icon::Sparkle => &["M12 3l1.9 5.6L19.5 10.5l-5.6 1.9L12 18l-1.9-5.6L4.5 10.5l5.6-1.9z"],
            Icon::Table => &["M3 5h18v14H3z", "M3 10h18", "M3 15h18", "M9 5v14"],
            Icon::Chart => &["M3 3v18h18", "M7 15l4-4 3 3 5-6"],
            Icon::Card => &["M3 6h18v12H3z", "M3 10h18", "M7 15h4"],
            Icon::Eye => &["M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7-10-7-10-7z", "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z"],
            Icon::EyeOff => &[
                "M10.6 5.1A10.6 10.6 0 0 1 12 5c6.4 0 10 7 10 7a17.6 17.6 0 0 1-2.4 3.3",
                "M6.6 6.6A17 17 0 0 0 2 12s3.6 7 10 7a10.5 10.5 0 0 0 5.4-1.6",
                "M9.9 9.9a3 3 0 0 0 4.2 4.2",
                "M3 3l18 18",
            ],
            Icon::Lock => &[
                "M5 11h14a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1z",
                "M8 11V7a4 4 0 0 1 8 0v4",
            ],
            Icon::PiggyBank => &[
                "M19 9.5c1 .4 2 1.4 2 2.5h-1.5c-.4 1.3-1.2 2.4-2.3 3.2V18h-3v-1.6a8 8 0 0 1-3.4 0V18h-3v-2.6C6.4 14.4 5.5 13 5.5 11.5 5.5 8.5 8.6 6 12.5 6c1.6 0 3.1.4 4.3 1.2L19 6z",
                "M15.5 10h.01",
            ],
            Icon::Flag => &["M5 21V4", "M5 4h11l-2 4 2 4H5"],
            Icon::Wallet => &["M3 7a2 2 0 0 1 2-2h13v4", "M3 7v11a2 2 0 0 0 2 2h15V9H5a2 2 0 0 1-2-2z", "M16 14.5h.01"],
            Icon::Grid => &[
                "M4 4h6v6H4z",
                "M14 4h6v6h-6z",
                "M4 14h6v6H4z",
                "M14 14h6v6h-6z",
            ],
            Icon::Repeat => &["M17 2l4 4-4 4", "M3 11V9a3 3 0 0 1 3-3h15", "M7 22l-4-4 4-4", "M21 13v2a3 3 0 0 1-3 3H3"],
            Icon::Trend => &["M3 17l6-6 4 4 8-8", "M15 7h6v6"],
            Icon::Import => &["M12 3v12", "M7 10l5 5 5-5", "M4 20h16"],
            Icon::Exchange => &["M4 8h15", "M15 4l4 4-4 4", "M20 16H5", "M9 12l-4 4 4 4"],
            Icon::ArrowDown => &["M12 5v14", "M19 12l-7 7-7-7"],
            Icon::ArrowUp => &["M12 19V5", "M5 12l7-7 7 7"],
            Icon::Calendar => &["M4 6h16v14H4z", "M4 10h16", "M8 3v4", "M16 3v4"],
            Icon::Refresh => &["M21 12a9 9 0 1 1-2.6-6.4", "M21 4v5h-5"],
            Icon::Phone => &["M8 2h8a2 2 0 0 1 2 2v16a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2z", "M11 18h2"],
            Icon::Pie => &["M21.2 15.9A10 10 0 1 1 8 2.8", "M22 12A10 10 0 0 0 12 2v10z"],
        }
    }
}

#[component]
pub fn Svg(icon: Icon, #[props(default = 20)] size: u32) -> Element {
    rsx! {
        svg {
            class: "icon",
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            {icon.paths().iter().map(|d| rsx! { path { d: "{d}" } })}
        }
    }
}
