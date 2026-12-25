// Rust 2021 | crates/core/src/sample.rs | demo project used by the CLI and the tests | all targets
use crate::color::Rgba;
use crate::document::Document;
use crate::editor::Editor;
use crate::error::ModelError;
use crate::geometry::Rect;
use crate::node::{
    AutoLayout, Constraints, CrossAlign, Direction, HConstraint, MainAlign, Node, NodeId, Padding,
    SizeMode, Sizing, TextAlignH, TextAlignV, TextData, VConstraint,
};
use crate::style::{Fill, GradientStop, Stroke};

pub const LOGIN_SCREEN: &str = "Login";
pub const HOME_SCREEN: &str = "Home";

const CRUST: Rgba = Rgba::rgb(0x11, 0x11, 0x1B);
const MANTLE: Rgba = Rgba::rgb(0x18, 0x18, 0x25);
const BASE: Rgba = Rgba::rgb(0x1E, 0x1E, 0x2E);
const SURFACE: Rgba = Rgba::rgb(0x31, 0x32, 0x44);
const OVERLAY: Rgba = Rgba::rgb(0x6C, 0x70, 0x86);
const SUBTEXT: Rgba = Rgba::rgb(0xA6, 0xAD, 0xC8);
const TEXT: Rgba = Rgba::rgb(0xCD, 0xD6, 0xF4);
const BLUE: Rgba = Rgba::rgb(0x89, 0xB4, 0xFA);
const MAUVE: Rgba = Rgba::rgb(0xCB, 0xA6, 0xF7);
const PINK: Rgba = Rgba::rgb(0xF3, 0x8B, 0xA8);

/// Two phone screens: `Login` shows auto layout, `Home` shows constraints and a space-between row.
pub fn sample_document() -> Result<Document, ModelError> {
    let mut editor = Editor::new(Document::new("Sample app"));
    build_login(&mut editor)?;
    build_home(&mut editor)?;
    Ok(editor.into_document())
}

fn centered() -> (TextAlignH, TextAlignV) {
    (TextAlignH::Center, TextAlignV::Center)
}

fn build_login(editor: &mut Editor) -> Result<NodeId, ModelError> {
    let login = editor.add_node(
        None,
        None,
        Node::frame(LOGIN_SCREEN, Rect::new(0.0, 0.0, 390.0, 844.0))
            .with_solid(CRUST)
            .with_clips(true)
            .with_auto_layout(AutoLayout {
                direction: Direction::Vertical,
                spacing: 16.0,
                padding: Padding::new(24.0, 64.0, 24.0, 24.0),
                main_align: MainAlign::Center,
                cross_align: CrossAlign::Center,
            }),
    )?;

    editor.add_node(
        Some(login),
        None,
        Node::ellipse("Logo", Rect::new(0.0, 0.0, 96.0, 96.0)).with_fill(Fill::LinearGradient {
            angle_deg: 45.0,
            stops: vec![
                GradientStop {
                    pos: 0.0,
                    color: BLUE,
                },
                GradientStop {
                    pos: 1.0,
                    color: MAUVE,
                },
            ],
        }),
    )?;

    let (h, v) = centered();
    editor.add_node(
        Some(login),
        None,
        Node::text(
            "Title",
            Rect::new(0.0, 0.0, 342.0, 34.0),
            TextData::new("Welcome back", 28.0, TEXT)
                .weight(700)
                .align(h, v),
        )
        .with_sizing(Sizing::new(SizeMode::Fill, SizeMode::Hug)),
    )?;
    editor.add_node(
        Some(login),
        None,
        Node::text(
            "Subtitle",
            Rect::new(0.0, 0.0, 342.0, 20.0),
            TextData::new("Sign in to continue", 14.0, SUBTEXT).align(h, v),
        )
        .with_sizing(Sizing::new(SizeMode::Fill, SizeMode::Hug)),
    )?;

    for (name, placeholder) in [("EmailField", "Email"), ("PasswordField", "Password")] {
        let field = editor.add_node(
            Some(login),
            None,
            Node::frame(name, Rect::new(0.0, 0.0, 342.0, 52.0))
                .with_solid(BASE)
                .with_stroke(Stroke::new(SURFACE, 1.0))
                .with_corner_radius(12.0)
                .with_sizing(Sizing::new(SizeMode::Fill, SizeMode::Fixed)),
        )?;
        editor.add_node(
            Some(field),
            None,
            Node::text(
                "Placeholder",
                Rect::new(16.0, 15.0, 200.0, 22.0),
                TextData::new(placeholder, 15.0, OVERLAY)
                    .align(TextAlignH::Left, TextAlignV::Center),
            )
            .with_constraints(Constraints::new(HConstraint::Left, VConstraint::Center)),
        )?;
    }

    editor.add_node(
        Some(login),
        None,
        Node::button(
            "LoginButton",
            Rect::new(0.0, 0.0, 342.0, 52.0),
            TextData::new("Log in", 16.0, CRUST).weight(600).align(h, v),
        )
        .with_solid(BLUE)
        .with_corner_radius(12.0)
        .with_sizing(Sizing::new(SizeMode::Fill, SizeMode::Fixed)),
    )?;
    editor.add_node(
        Some(login),
        None,
        Node::text(
            "ForgotPassword",
            Rect::new(0.0, 0.0, 342.0, 20.0),
            TextData::new("Forgot password?", 14.0, BLUE).align(h, v),
        )
        .with_sizing(Sizing::new(SizeMode::Fill, SizeMode::Hug)),
    )?;
    Ok(login)
}

fn build_home(editor: &mut Editor) -> Result<NodeId, ModelError> {
    let home = editor.add_node(
        None,
        None,
        Node::frame(HOME_SCREEN, Rect::new(470.0, 0.0, 390.0, 844.0))
            .with_solid(BASE)
            .with_clips(true),
    )?;

    let top_bar = editor.add_node(
        Some(home),
        None,
        Node::frame("TopBar", Rect::new(0.0, 0.0, 390.0, 96.0))
            .with_solid(MANTLE)
            .with_constraints(Constraints::new(HConstraint::LeftRight, VConstraint::Top)),
    )?;
    editor.add_node(
        Some(top_bar),
        None,
        Node::text(
            "Heading",
            Rect::new(24.0, 52.0, 200.0, 28.0),
            TextData::new("Home", 22.0, TEXT).weight(700),
        )
        .with_constraints(Constraints::new(HConstraint::Left, VConstraint::Bottom)),
    )?;

    let card = editor.add_node(
        Some(home),
        None,
        Node::frame("Card", Rect::new(35.0, 200.0, 320.0, 180.0))
            .with_solid(SURFACE)
            .with_corner_radius(20.0)
            .with_constraints(Constraints::new(HConstraint::Center, VConstraint::Top)),
    )?;
    editor.add_node(
        Some(card),
        None,
        Node::text(
            "BalanceLabel",
            Rect::new(20.0, 20.0, 120.0, 20.0),
            TextData::new("Balance", 14.0, SUBTEXT),
        ),
    )?;
    editor.add_node(
        Some(card),
        None,
        Node::text(
            "BalanceAmount",
            Rect::new(20.0, 52.0, 280.0, 40.0),
            TextData::new("$1,284.50", 32.0, TEXT).weight(700),
        )
        .with_constraints(Constraints::new(HConstraint::LeftRight, VConstraint::Top)),
    )?;

    editor.add_node(
        Some(home),
        None,
        Node::ellipse("AddButton", Rect::new(310.0, 668.0, 56.0, 56.0))
            .with_solid(PINK)
            .with_constraints(Constraints::new(HConstraint::Right, VConstraint::Bottom)),
    )?;

    let nav = editor.add_node(
        Some(home),
        None,
        Node::frame("BottomNav", Rect::new(0.0, 764.0, 390.0, 80.0))
            .with_solid(MANTLE)
            .with_constraints(Constraints::new(
                HConstraint::LeftRight,
                VConstraint::Bottom,
            ))
            .with_auto_layout(AutoLayout {
                direction: Direction::Horizontal,
                spacing: 0.0,
                padding: Padding::new(24.0, 12.0, 24.0, 12.0),
                main_align: MainAlign::SpaceBetween,
                cross_align: CrossAlign::Center,
            }),
    )?;
    let (h, v) = centered();
    for (name, label) in [
        ("TabHome", "Home"),
        ("TabSearch", "Search"),
        ("TabProfile", "Profile"),
    ] {
        editor.add_node(
            Some(nav),
            None,
            Node::button(
                name,
                Rect::new(0.0, 0.0, 88.0, 48.0),
                TextData::new(label, 13.0, SUBTEXT).align(h, v),
            ),
        )?;
    }
    Ok(home)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by_name(doc: &Document, name: &str) -> NodeId {
        doc.preorder()
            .into_iter()
            .find(|id| doc.node(*id).is_some_and(|n| n.name == name))
            .unwrap_or_else(|| panic!("no node named {name}"))
    }

    #[test]
    fn sample_is_a_valid_document_with_two_screens() {
        let doc = sample_document().unwrap();
        assert!(doc.validate().is_ok());
        assert_eq!(doc.roots().len(), 2);
        assert_eq!(doc.node_count(), 21);
    }

    #[test]
    fn login_children_are_laid_out_by_the_list() {
        let doc = sample_document().unwrap();
        // content 326 + 6 gaps of 16 = 422; inner height 844-64-24 = 756; centred -> starts at 64+167
        let logo = doc.node(by_name(&doc, "Logo")).unwrap().rect;
        assert_eq!(logo, Rect::new(147.0, 231.0, 96.0, 96.0));
        let title = doc.node(by_name(&doc, "Title")).unwrap().rect;
        assert_eq!(title, Rect::new(24.0, 343.0, 342.0, 34.0));
        let button = doc.node(by_name(&doc, "LoginButton")).unwrap().rect;
        assert_eq!((button.x, button.w, button.h), (24.0, 342.0, 52.0));
    }
}
