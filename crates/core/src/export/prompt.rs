// Rust 2021 | crates/core/src/export/prompt.rs | renders PROMPT.md, the instructions that travel with design.json | all targets
const TEMPLATE: &str = include_str!("PROMPT_TEMPLATE.md");

/// `screens` holds (name, design width, design height) in export order.
pub(crate) fn render(project: &str, screens: &[(String, f32, f32)], has_previews: bool) -> String {
    let screen_list = screens
        .iter()
        .map(|(name, w, h)| format!("`{name}` ({w}x{h})"))
        .collect::<Vec<_>>()
        .join(", ");
    let previews = if has_previews {
        "A PNG preview of each screen is in `previews/`. Use it only to understand intent; `design.json` is the source of truth."
    } else {
        "No preview images are included; rely on `design.json`."
    };
    // The project name goes in last so that placeholders inside it are never expanded.
    TEMPLATE
        .replace("{{SCREENS}}", &screen_list)
        .replace("{{PREVIEWS}}", previews)
        .replace("{{PROJECT}}", project)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_replaced() {
        let text = render(
            "My App",
            &[
                ("Login".to_owned(), 390.0, 844.0),
                ("Home".to_owned(), 390.0, 844.0),
            ],
            false,
        );
        assert!(text.contains("Project: **My App**"));
        assert!(text.contains("`Login` (390x844), `Home` (390x844)"));
        assert!(text.contains("No preview images"));
        assert!(
            !text.contains("{{"),
            "unreplaced placeholder left in the template"
        );
    }

    #[test]
    fn project_names_cannot_inject_placeholders() {
        let text = render("{{SCREENS}}", &[("A".to_owned(), 1.0, 2.0)], true);
        assert!(text.contains("Project: **{{SCREENS}}**"));
        assert!(text.contains("A PNG preview of each screen"));
    }

    #[test]
    fn example_json_in_the_template_is_valid() {
        let start = TEMPLATE.find("```json\n").unwrap() + "```json\n".len();
        let end = start + TEMPLATE[start..].find("```").unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&TEMPLATE[start..end]).unwrap();
        assert_eq!(parsed["class"], "Frame");
        assert_eq!(parsed["children"][0]["text"]["fontWeight"], 700);
    }
}
