// Rust 2021 | crates/app/src/menu.rs | pure helpers for the main menu: ages, names, the blank project | all targets
use pocketframe_core::color::Rgba;
use pocketframe_core::geometry::Rect;
use pocketframe_core::node::Node;
use pocketframe_core::{Document, ModelError};

/// Name of the bundled sample project once it is in the project list.
pub const DEMO_NAME: &str = "Demo project";
/// Size of the first screen of a new project: a common phone, in design pixels.
pub const NEW_SCREEN_SIZE: (f32, f32) = (390.0, 844.0);

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeRow {
    pub name: String,
    pub subtitle: String,
}

/// What the main menu shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HomeData {
    /// The project "Continue last project" would open.
    pub continue_row: Option<HomeRow>,
    /// Most recently opened first.
    pub recents: Vec<HomeRow>,
    /// False when the app runs without a project folder, so nothing can be listed or kept.
    pub storage_available: bool,
}

/// `text` cut to at most `max_chars` characters with an ellipsis; whole characters only.
pub fn shorten(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let kept: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

/// "just now", "5 min ago", "3 h ago", "yesterday", "4 days ago", "2 weeks ago", "3 months ago".
/// A time in the future (clock changed) reads "just now".
pub fn format_age(now_ms: u64, then_ms: u64) -> String {
    let age = now_ms.saturating_sub(then_ms);
    if age < MINUTE_MS {
        "just now".to_string()
    } else if age < HOUR_MS {
        format!("{} min ago", age / MINUTE_MS)
    } else if age < DAY_MS {
        format!("{} h ago", age / HOUR_MS)
    } else if age < 2 * DAY_MS {
        "yesterday".to_string()
    } else if age < 14 * DAY_MS {
        format!("{} days ago", age / DAY_MS)
    } else if age < 60 * DAY_MS {
        format!("{} weeks ago", age / (7 * DAY_MS))
    } else {
        format!("{} months ago", age / (30 * DAY_MS))
    }
}

/// "Untitled 1", or the lowest "Untitled N" that no project uses yet.
pub fn next_untitled_name<'a>(existing: impl IntoIterator<Item = &'a str>) -> String {
    let taken: Vec<&str> = existing.into_iter().collect();
    let mut number = 1usize;
    while taken.contains(&format!("Untitled {number}").as_str()) {
        number += 1;
    }
    format!("Untitled {number}")
}

/// A new project: one empty white phone screen.
pub fn blank_project(name: &str) -> Result<Document, ModelError> {
    let mut document = Document::new(name);
    let (w, h) = NEW_SCREEN_SIZE;
    document.add_node(
        None,
        None,
        Node::frame("Screen 1", Rect::new(0.0, 0.0, w, h))
            .with_solid(Rgba::rgb(255, 255, 255))
            .with_clips(true),
    )?;
    Ok(document)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_read_naturally() {
        let now = 100 * DAY_MS;
        assert_eq!(format_age(now, now), "just now");
        assert_eq!(format_age(now, now - 59_999), "just now");
        assert_eq!(format_age(now, now - MINUTE_MS), "1 min ago");
        assert_eq!(format_age(now, now - 59 * MINUTE_MS), "59 min ago");
        assert_eq!(format_age(now, now - HOUR_MS), "1 h ago");
        assert_eq!(format_age(now, now - 23 * HOUR_MS), "23 h ago");
        assert_eq!(format_age(now, now - DAY_MS), "yesterday");
        assert_eq!(format_age(now, now - 3 * DAY_MS), "3 days ago");
        assert_eq!(format_age(now, now - 14 * DAY_MS), "2 weeks ago");
        assert_eq!(format_age(now, now - 59 * DAY_MS), "8 weeks ago");
        assert_eq!(format_age(now, now - 90 * DAY_MS), "3 months ago");
    }

    #[test]
    fn long_names_are_cut_on_character_boundaries() {
        assert_eq!(shorten("Short", 10), "Short");
        assert_eq!(shorten("exactly ten", 11), "exactly ten");
        assert_eq!(shorten("A very long project name", 10), "A very lo…");
        assert_eq!(shorten("ありがとうございます", 4), "ありが…");
        assert_eq!(shorten("abc", 0), "…");
    }

    #[test]
    fn a_time_in_the_future_is_just_now() {
        assert_eq!(format_age(1_000, 5_000_000), "just now");
        assert_eq!(format_age(0, u64::MAX), "just now");
    }

    #[test]
    fn untitled_names_fill_the_gaps() {
        assert_eq!(next_untitled_name([]), "Untitled 1");
        assert_eq!(next_untitled_name(["Untitled 1", "Other"]), "Untitled 2");
        assert_eq!(next_untitled_name(["Untitled 2"]), "Untitled 1");
        assert_eq!(
            next_untitled_name(["Untitled 1", "Untitled 2", "Untitled 4"]),
            "Untitled 3"
        );
    }

    #[test]
    fn a_blank_project_has_one_phone_screen() {
        let document = blank_project("Untitled 1").unwrap();
        assert_eq!(document.name(), "Untitled 1");
        assert_eq!(document.roots().len(), 1);
        assert_eq!(document.node_count(), 1);
        let screen = document.node(document.roots()[0]).unwrap();
        assert_eq!(screen.rect.w, 390.0);
        assert_eq!(screen.rect.h, 844.0);
    }
}
