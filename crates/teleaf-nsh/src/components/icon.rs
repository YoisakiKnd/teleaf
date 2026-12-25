use nsh_core::{
    element::{ImageSrc, svg},
    prelude::*,
};

#[derive(Clone, Copy)]
pub enum Icon {
    Leaf,
    Palette,
    Search,
    Settings,
    Sidebar,
    DockRight,
    Float,
    Attach,
    Smile,
    Send,
    Check,
    Reply,
    Forward,
    Copy,
    Edit,
    Trash,
    Repeat,
    External,
    Link,
    Pin,
    Pushpin,
    Bell,
    Mute,
    Details,
    More,
    Close,
    Read,
    Down,
    Back,
    Select,
    Bookmark,
    File,
    Play,
    Pause,
    Mic,
    Help,
    Proxy,
    Folder,
    Plus,
    Minus,
    Download,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronDown,
    Location,
    Phone,
    User,
    Calendar,
    Clock,
    Alert,
    List,
}

pub fn icon(kind: Icon, color: AdaptiveColor) -> impl IntoElement {
    icon_sized(kind, 19., color)
}

pub fn icon_sized(kind: Icon, size: f32, color: AdaptiveColor) -> impl IntoElement {
    use Icon::*;
    let filled = matches!(kind, Send | Play | Pause);
    let path = match kind {
        Leaf => "M4 15C1.5 7.5 7 4 17 2.5c.3 9.4-3.6 15-11 13M2.5 18 13 7.5M8 12.5V9m1.5 1.5h3.2",
        Palette => {
            "M10 2.5a7.5 7.5 0 1 0 0 15c2.4 0 1.2-2.5 1.2-3.5 0-3 6.3.3 6.3-4.7C17.5 5.6 14.3 2.5 10 2.5ZM6 10h.1M8 6.7h.1M12 6.7h.1M14 9.3h.1"
        }
        Search => "M13.8 8.4a5.4 5.4 0 1 1-10.8 0 5.4 5.4 0 0 1 10.8 0ZM12.4 12.4 17 17",
        Settings => {
            "M10 12.6a2.6 2.6 0 1 0 0-5.2 2.6 2.6 0 0 0 0 5.2ZM16.2 11a6.4 6.4 0 0 0 0-2l1.6-1.2-1.5-2.6-1.9.7a6.2 6.2 0 0 0-1.7-1L12.4 3h-3l-.3 1.9a6.2 6.2 0 0 0-1.7 1l-1.9-.7-1.5 2.6L5.6 9a6.4 6.4 0 0 0 0 2L4 12.2l1.5 2.6 1.9-.7c.5.4 1.1.8 1.7 1l.3 1.9h3l.3-1.9c.6-.2 1.2-.6 1.7-1l1.9.7 1.5-2.6L16.2 11Z"
        }
        DockRight => {
            "M3 3.5h14a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1ZM12 3.5v13"
        }
        Float => {
            "M6 13H3a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h11a1 1 0 0 1 1 1v2M8 8h9a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1H8a1 1 0 0 1-1-1V9a1 1 0 0 1 1-1Z"
        }
        Sidebar => {
            "M3 4h14a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1ZM7.5 4v12"
        }
        Details => "M10 17.5a7.5 7.5 0 1 1 0-15 7.5 7.5 0 0 1 0 15ZM10 9.2v4.5M10 6.4h.01",
        Attach => {
            "M15.4 9.2 8.9 15.7a4.2 4.2 0 0 1-6-6l7.3-7.3a2.8 2.8 0 0 1 4 4l-7.2 7.2a1.4 1.4 0 0 1-2-2l6.5-6.5"
        }
        Smile => {
            "M17.5 10a7.5 7.5 0 1 1-15 0 7.5 7.5 0 0 1 15 0ZM7.3 8.2h.02M12.7 8.2h.02M6.8 12.1c.8 1.4 2 2.1 3.2 2.1s2.4-.7 3.2-2.1"
        }
        Send => {
            "M2.6 9.4 16.9 3.3c.6-.25 1.2.3.98.94l-4.6 13.1c-.24.7-1.2.76-1.54.1L9.2 12.6l4.3-4.9-5.3 3.9-5.4-1.1c-.68-.15-.74-1.1-.2-1.1Z"
        }
        Check => "M3.5 10.5 7.8 14.8 16.5 5.5",
        Read => "M1.8 10.5 5.6 14.3 13.4 5.8M7.6 11.4l2.3 2.9 8.2-8.5",
        Reply => "M8.5 4.5 3 9.5l5.5 5V11c4.5 0 7.2 1.6 8.5 4.5-.6-5-3.5-8-8.5-8V4.5Z",
        Forward => "M11.5 4.5 17 9.5l-5.5 5V11c-4.5 0-7.2 1.6-8.5 4.5.6-5 3.5-8 8.5-8V4.5Z",
        Copy => {
            "M7.5 7.5h8a1.5 1.5 0 0 1 1.5 1.5v7.5a1.5 1.5 0 0 1-1.5 1.5h-8A1.5 1.5 0 0 1 6 16.5V9a1.5 1.5 0 0 1 1.5-1.5ZM4.5 12.5H4A1.5 1.5 0 0 1 2.5 11V4A1.5 1.5 0 0 1 4 2.5h7A1.5 1.5 0 0 1 12.5 4v.5"
        }
        Edit => "M13.6 3.4a1.6 1.6 0 0 1 2.3 2.3L6.8 14.8l-3.3.9.9-3.3 9.2-9ZM12.2 4.8l2.3 2.3",
        Trash => {
            "M4 5.8h12M7.5 5.8V4.2a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v1.6M5.5 5.8l.7 10a1.5 1.5 0 0 0 1.5 1.4h4.6a1.5 1.5 0 0 0 1.5-1.4l.7-10M8.5 9v5M11.5 9v5"
        }
        Repeat => {
            "M14.5 3.5 17 6l-2.5 2.5M3.5 9.5V8A2 2 0 0 1 5.5 6H17M5.5 16.5 3 14l2.5-2.5M16.5 10.5V12a2 2 0 0 1-2 2H3"
        }
        External => {
            "M11.5 3.5h5v5M16.5 3.5 9.5 10.5M14.5 11.5v4a1.5 1.5 0 0 1-1.5 1.5h-8A1.5 1.5 0 0 1 3.5 15.5v-8A1.5 1.5 0 0 1 5 6h4"
        }
        Link => {
            "M8.5 11.5a3.5 3.5 0 0 0 5 0l2.2-2.2a3.5 3.5 0 0 0-5-5L9.5 5.5M11.5 8.5a3.5 3.5 0 0 0-5 0l-2.2 2.2a3.5 3.5 0 0 0 5 5l1.2-1.2"
        }
        Pushpin => "M6 3h8M7 3v5l-3 3v1h12v-1l-3-3V3M10 12v5",
        Pin => "M11.8 2.8 17.2 8.2l-2.4.9-3.1 3.6-6.4-6.4 3.6-3.1.9-2.4ZM7.8 12.2 3.2 16.8",
        Bell => "M4 13.8h12l-1.5-2.3V8.2a4.5 4.5 0 0 0-9 0v3.3L4 13.8ZM8.3 16.4a2 2 0 0 0 3.4 0",
        Mute => {
            "M4 13.8h9.8M5.5 11.2V8.2M8.3 4a4.5 4.5 0 0 1 6.2 4.2v2.6M8.3 16.4a2 2 0 0 0 3.4 0M3 3l14 14"
        }
        More => "M4.5 10a1.1 1.1 0 1 0 0 .02M10 10a1.1 1.1 0 1 0 0 .02M15.5 10a1.1 1.1 0 1 0 0 .02",
        Close => "M5 5l10 10M5 15 15 5",
        Down => "M5 8.5l5 5 5-5M10 3.5v9.8",
        Back => "M12.5 4 6.5 10l6 6",
        Select => "M10 17.5a7.5 7.5 0 1 1 0-15 7.5 7.5 0 0 1 0 15ZM6.8 10.2l2.2 2.2 4.4-4.6",
        Bookmark => "M5 3h10a1 1 0 0 1 1 1v13l-6-3.8L4 17V4a1 1 0 0 1 1-1Z",
        File => "M5.5 2.5h6l4 4v10a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-13a1 1 0 0 1 1-1ZM11.5 2.5v4h4",
        Play => "M6.5 4.5 15.5 10l-9 5.5V4.5Z",
        Pause => "M5.5 4.5h3v11h-3v-11Zm6 0h3v11h-3v-11Z",
        Mic => {
            "M10 2.5a2.5 2.5 0 0 1 2.5 2.5v4.5a2.5 2.5 0 0 1-5 0V5A2.5 2.5 0 0 1 10 2.5ZM5.5 9.5a4.5 4.5 0 0 0 9 0M10 14v3.5M7.5 17.5h5"
        }
        Help => {
            "M10 17.5a7.5 7.5 0 1 1 0-15 7.5 7.5 0 0 1 0 15ZM8.1 7.6a2.1 2.1 0 0 1 4 .8c0 1.4-2.1 1.8-2.1 3M10 14.2h.01"
        }
        Proxy => {
            "M10 2.5 16 5v4.6c0 4-2.6 6.8-6 8-3.4-1.2-6-4-6-8V5l6-2.5ZM7.6 10.2l1.7 1.7 3.3-3.5"
        }
        Folder => {
            "M2.5 5.5A1.5 1.5 0 0 1 4 4h4l1.6 1.8H16A1.5 1.5 0 0 1 17.5 7.3v7.2A1.5 1.5 0 0 1 16 16H4a1.5 1.5 0 0 1-1.5-1.5v-9Z"
        }
        Minus => "M4.5 10h11",
        Download => "M10 2.5v10m-4-4 4 4 4-4M3.5 13.5v2.2a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1v-2.2",
        ChevronLeft => "M12.5 4.5 7 10l5.5 5.5",
        ChevronRight => "M7.5 4.5 13 10l-5.5 5.5",
        Plus => "M10 4.5v11M4.5 10h11",
        ChevronUp => "M5.5 12.2 10 7.7l4.5 4.5",
        ChevronDown => "M5.5 7.8 10 12.3l4.5-4.5",
        Location => {
            "M10 17.2s5.2-4.5 5.2-8.7a5.2 5.2 0 1 0-10.4 0c0 4.2 5.2 8.7 5.2 8.7ZM10 10.6a2.1 2.1 0 1 0 0-4.2 2.1 2.1 0 0 0 0 4.2Z"
        }
        Phone => {
            "M5.2 3.5h2.2l1.1 3.1-1.5 1.2a9.5 9.5 0 0 0 5.2 5.2l1.2-1.5 3.1 1.1v2.2a1.7 1.7 0 0 1-1.7 1.7A11.8 11.8 0 0 1 3.5 5.2 1.7 1.7 0 0 1 5.2 3.5Z"
        }
        User => "M10 10.2a3.3 3.3 0 1 0 0-6.6 3.3 3.3 0 0 0 0 6.6ZM4.2 16.5a5.8 5.8 0 0 1 11.6 0",
        Calendar => {
            "M4 5.5h12a1.5 1.5 0 0 1 1.5 1.5v8.5A1.5 1.5 0 0 1 16 17H4a1.5 1.5 0 0 1-1.5-1.5V7A1.5 1.5 0 0 1 4 5.5ZM6.5 3v2.5M13.5 3v2.5M2.5 9h15"
        }
        Clock => "M10 17a7 7 0 1 1 0-14 7 7 0 0 1 0 14ZM10 6.5V10l2.4 1.6",
        Alert => "M10 17.5a7.5 7.5 0 1 1 0-15 7.5 7.5 0 0 1 0 15ZM10 6.5v4.5M10 13.8h.01",
        List => "M6.5 6h10M6.5 10h10M6.5 14h10M3.5 6h.01M3.5 10h.01M3.5 14h.01",
    };
    let markup = if filled {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" width="20" height="20"><path d="{path}" fill="currentColor"/></svg>"#
        )
    } else {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" width="20" height="20"><path d="{path}" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
        )
    };
    svg(ImageSrc::svg_markup(&markup))
        .w(px(size))
        .h(px(size))
        .text_color(color)
}
