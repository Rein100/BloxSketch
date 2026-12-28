// Rust 2021 | crates/render/src/scene.rs | Document -> world-space display list | all targets
//! Draw order per node: fill, image, text, stroke, then the children (inside a clip when the node
//! clips its content). A node's opacity multiplies its own paint only, like the Roblox export does.
//! Hidden nodes drop their whole subtree; nodes without area draw no fill, image or stroke.
use pocketframe_core::document::{Document, MAX_DEPTH};
use pocketframe_core::geometry::Rect;
use pocketframe_core::node::{ImageScale, Node, NodeId, NodeKind};
use pocketframe_core::style::{Fill, StrokeAlign};

use crate::display::{
    Color, ColorStop, DisplayItem, DisplayList, ImageItem, LinearGradient, Paint, Shape,
};
use crate::geom::{Point, RectExt};
use crate::text::{FontBook, DEFAULT_FAMILY};

/// Drawn in place of an image whose asset is missing from the document. Uncalibrated.
pub const PLACEHOLDER_IMAGE_COLOR: Color = Color::new(0.55, 0.55, 0.58, 1.0);

#[derive(Debug, Clone, Default)]
pub struct SceneOptions {
    /// World-space rectangle that is on screen; everything outside of it is left out of the list.
    pub cull: Option<Rect>,
}

/// Absolute (canvas) rectangle of a node: its own rectangle shifted by every ancestor's origin.
pub fn world_rect(doc: &Document, id: NodeId) -> Option<Rect> {
    let node = doc.node(id)?;
    let origin = parent_origin(doc, node)?;
    Some(Rect::new(
        origin.x + node.rect.x,
        origin.y + node.rect.y,
        node.rect.w,
        node.rect.h,
    ))
}

fn parent_origin(doc: &Document, node: &Node) -> Option<Point> {
    let mut x = 0.0;
    let mut y = 0.0;
    let mut parent = node.parent;
    let mut steps = 0;
    while let Some(id) = parent {
        steps += 1;
        if steps > MAX_DEPTH + 2 {
            return None;
        }
        let p = doc.node(id)?;
        x += p.rect.x;
        y += p.rect.y;
        parent = p.parent;
    }
    Some(Point::new(x, y))
}

/// Outline used for fill, stroke, clipping, image masking and hit-testing.
pub fn node_shape(node: &Node, world: Rect) -> Shape {
    match node.kind {
        NodeKind::Ellipse => Shape::Ellipse { rect: world },
        _ => Shape::Rect {
            rect: world,
            radius: if node.corner_radius.is_finite() {
                node.corner_radius.max(0.0)
            } else {
                0.0
            },
        },
    }
}

/// Start and end of a gradient line. `angle_deg` 0 runs left to right and 90 top to bottom; the line
/// is as long as the rectangle's extent along that direction, so 45 degrees on a square runs corner
/// to corner (the CSS rule; not verified against Roblox UIGradient).
pub fn gradient_line(rect: &Rect, angle_deg: f32) -> (Point, Point) {
    let radians = if angle_deg.is_finite() {
        f64::from(angle_deg).to_radians()
    } else {
        0.0
    };
    let snap = |v: f64| if v.abs() < 1.0e-9 { 0.0 } else { v };
    let (dx, dy) = (snap(radians.cos()) as f32, snap(radians.sin()) as f32);
    let length = (rect.w * dx).abs() + (rect.h * dy).abs();
    let center = rect.center();
    let half = Point::new(dx * length * 0.5, dy * length * 0.5);
    (center - half, center + half)
}

/// Where an image goes inside its node: the destination rectangle and the visible part of the
/// picture in 0..1 texture coordinates.
pub fn image_placement(world: Rect, width: u32, height: u32, scale: ImageScale) -> (Rect, Rect) {
    let full = Rect::new(0.0, 0.0, 1.0, 1.0);
    if width == 0 || height == 0 || world.w <= 0.0 || world.h <= 0.0 {
        return (world, full);
    }
    let (iw, ih) = (width as f32, height as f32);
    match scale {
        ImageScale::Stretch => (world, full),
        ImageScale::Fit => {
            let factor = (world.w / iw).min(world.h / ih);
            let (dw, dh) = (iw * factor, ih * factor);
            let dest = Rect::new(
                world.x + (world.w - dw) / 2.0,
                world.y + (world.h - dh) / 2.0,
                dw,
                dh,
            );
            (dest, full)
        }
        ImageScale::Crop => {
            let factor = (world.w / iw).max(world.h / ih);
            let visible_w = world.w / (iw * factor);
            let visible_h = world.h / (ih * factor);
            let src = Rect::new(
                (1.0 - visible_w) / 2.0,
                (1.0 - visible_h) / 2.0,
                visible_w,
                visible_h,
            );
            (world, src)
        }
    }
}

/// Paint for a fill, or `None` when it draws nothing (no fill or fully transparent).
pub fn fill_paint(fill: &Fill, world: &Rect, opacity: f32) -> Option<Paint> {
    match fill {
        Fill::None => None,
        Fill::Solid { color } => {
            let color = Color::from_rgba(*color).with_opacity(opacity);
            (color.a > 0.0).then_some(Paint::Solid(color))
        }
        Fill::LinearGradient { angle_deg, stops } => {
            let mut previous = 0.0_f32;
            let converted: Vec<ColorStop> = stops
                .iter()
                .map(|stop| {
                    let pos = if stop.pos.is_finite() {
                        stop.pos.clamp(0.0, 1.0)
                    } else {
                        previous
                    };
                    previous = pos.max(previous);
                    ColorStop {
                        pos: previous,
                        color: Color::from_rgba(stop.color).with_opacity(opacity),
                    }
                })
                .collect();
            match converted.len() {
                0 => None,
                1 => (converted[0].color.a > 0.0).then_some(Paint::Solid(converted[0].color)),
                _ => {
                    if converted.iter().all(|s| s.color.a <= 0.0) {
                        return None;
                    }
                    let (start, end) = gradient_line(world, *angle_deg);
                    Some(Paint::Linear(LinearGradient {
                        start,
                        end,
                        stops: converted,
                    }))
                }
            }
        }
    }
}

pub fn build_display_list(
    doc: &Document,
    roots: &[NodeId],
    fonts: &FontBook,
    options: &SceneOptions,
) -> DisplayList {
    let mut builder = Builder {
        doc,
        fonts,
        cull: options.cull.filter(|c| c.is_finite()),
        list: DisplayList::new(),
    };
    for &id in roots {
        let Some(node) = doc.node(id) else { continue };
        let Some(origin) = parent_origin(doc, node) else {
            continue;
        };
        builder.node(id, origin, 0);
    }
    builder.list.remove_empty_clips();
    builder.list
}

struct Builder<'a> {
    doc: &'a Document,
    fonts: &'a FontBook,
    cull: Option<Rect>,
    list: DisplayList,
}

impl Builder<'_> {
    fn on_screen(&self, rect: &Rect) -> bool {
        self.cull.is_none_or(|cull| rect.intersects(&cull))
    }

    fn node(&mut self, id: NodeId, origin: Point, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let Some(node) = self.doc.node(id) else {
            return;
        };
        if !node.visible || !node.rect.is_finite() {
            return;
        }
        let world = Rect::new(
            origin.x + node.rect.x,
            origin.y + node.rect.y,
            node.rect.w.max(0.0),
            node.rect.h.max(0.0),
        );
        if !world.is_finite() {
            return;
        }
        let has_area = world.w > 0.0 && world.h > 0.0;
        if node.clips_content && (!has_area || !self.on_screen(&world)) {
            return;
        }
        let shape = node_shape(node, world);
        self.own_paint(node, world, shape, has_area);

        if node.clips_content {
            self.list.push(DisplayItem::PushClip { shape });
        }
        for &child in &node.children {
            self.node(child, world.origin(), depth + 1);
        }
        if node.clips_content {
            self.list.push(DisplayItem::PopClip);
        }
    }

    fn own_paint(&mut self, node: &Node, world: Rect, shape: Shape, has_area: bool) {
        let opacity = if node.opacity.is_nan() {
            1.0
        } else {
            node.opacity.clamp(0.0, 1.0)
        };
        if opacity <= 0.0 {
            return;
        }
        if has_area && self.on_screen(&world) {
            if let Some(paint) = fill_paint(&node.fill, &world, opacity) {
                self.list.push(DisplayItem::Fill {
                    node: node.id,
                    shape,
                    paint,
                });
            }
            if let NodeKind::Image(image) = &node.kind {
                self.image(node, image, world, shape, opacity);
            }
        }
        if let NodeKind::Text(text) | NodeKind::Button(text) = &node.kind {
            self.text(node, text, world, opacity);
        }
        if let (true, Some(stroke)) = (has_area, &node.stroke) {
            let t = stroke.thickness;
            if t.is_finite() && t > 0.0 {
                let reach = match stroke.align {
                    StrokeAlign::Inside => 0.0,
                    StrokeAlign::Center => t / 2.0,
                    StrokeAlign::Outside => t,
                };
                let color = Color::from_rgba(stroke.color).with_opacity(opacity);
                if color.a > 0.0 && self.on_screen(&world.inflate(reach)) {
                    self.list.push(DisplayItem::Stroke {
                        node: node.id,
                        shape,
                        width: t,
                        align: stroke.align,
                        color,
                    });
                }
            }
        }
    }

    fn image(
        &mut self,
        node: &Node,
        image: &pocketframe_core::node::ImageData,
        world: Rect,
        shape: Shape,
        opacity: f32,
    ) {
        match self.doc.asset(&image.asset) {
            None => {
                self.list.warn(format!(
                    "image asset '{}' is missing from the document",
                    image.asset
                ));
                self.list.push(DisplayItem::Fill {
                    node: node.id,
                    shape,
                    paint: Paint::Solid(PLACEHOLDER_IMAGE_COLOR.with_opacity(opacity)),
                });
            }
            Some(asset) => {
                let (dest, src) = image_placement(world, asset.width, asset.height, image.scale);
                self.list.push(DisplayItem::Image(ImageItem {
                    node: node.id,
                    asset: asset.name.clone(),
                    shape,
                    dest,
                    src,
                    tint: image.tint.map(Color::from_rgba),
                    opacity,
                }));
            }
        }
    }

    fn text(
        &mut self,
        node: &Node,
        text: &pocketframe_core::node::TextData,
        world: Rect,
        opacity: f32,
    ) {
        let color = Color::from_rgba(text.color).with_opacity(opacity);
        if text.content.is_empty() || color.a <= 0.0 {
            return;
        }
        let Some(layout) = self.fonts.layout(text, Some(world.w)) else {
            self.list.warn(format!(
                "text in '{}' was not drawn: no usable font or invalid font size",
                node.name
            ));
            return;
        };
        if let Some(requested) = &layout.substituted_from {
            self.list.warn(format!(
                "font '{requested}' is not available; text is drawn with {DEFAULT_FAMILY}"
            ));
        }
        if !self.on_screen(&layout.bounds(&world, text.align_h, text.align_v)) {
            return;
        }
        self.list.push(DisplayItem::Text {
            node: node.id,
            color,
            glyphs: layout.place(&world, text.align_h, text.align_v),
        });
    }
}

#[cfg(all(test, feature = "bundled-fonts"))]
mod tests {
    use super::*;
    use pocketframe_core::color::Rgba;
    use pocketframe_core::node::{TextAlignH, TextAlignV, TextData};
    use pocketframe_core::sample::sample_document;
    use pocketframe_core::style::{GradientStop, Stroke};

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    fn build(doc: &Document, cull: Option<Rect>) -> DisplayList {
        build_display_list(
            doc,
            doc.roots(),
            &FontBook::bundled(),
            &SceneOptions { cull },
        )
    }

    fn id_named(doc: &Document, name: &str) -> NodeId {
        doc.preorder()
            .into_iter()
            .find(|id| doc.node(*id).is_some_and(|n| n.name == name))
            .unwrap_or_else(|| panic!("no node named {name}"))
    }

    fn items_of(list: &DisplayList, node: NodeId) -> Vec<&'static str> {
        list.items
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Fill { node: n, .. } if *n == node => Some("fill"),
                DisplayItem::Stroke { node: n, .. } if *n == node => Some("stroke"),
                DisplayItem::Text { node: n, .. } if *n == node => Some("text"),
                DisplayItem::Image(i) if i.node == node => Some("image"),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn gradient_lines_follow_the_css_rule() {
        let square = Rect::new(0.0, 0.0, 100.0, 100.0);
        let (a, b) = gradient_line(&square, 0.0);
        assert!(close(a.x, 0.0) && close(b.x, 100.0) && close(a.y, 50.0) && close(b.y, 50.0));
        let (a, b) = gradient_line(&square, 90.0);
        assert!(close(a.y, 0.0) && close(b.y, 100.0) && close(a.x, 50.0) && close(b.x, 50.0));
        let (a, b) = gradient_line(&square, 45.0);
        assert!(close(a.x, 0.0) && close(a.y, 0.0) && close(b.x, 100.0) && close(b.y, 100.0));
        // a wide rectangle at 90 degrees only spans its height
        let (a, b) = gradient_line(&Rect::new(10.0, 20.0, 300.0, 40.0), 90.0);
        assert!(close(a.y, 20.0) && close(b.y, 60.0));
        let (a, b) = gradient_line(&square, f32::NAN);
        assert!(close(a.x, 0.0) && close(b.x, 100.0));
    }

    #[test]
    fn image_placement_modes() {
        let world = Rect::new(0.0, 0.0, 200.0, 100.0);
        let (dest, src) = image_placement(world, 100, 100, ImageScale::Stretch);
        assert_eq!((dest, src), (world, Rect::new(0.0, 0.0, 1.0, 1.0)));
        let (dest, src) = image_placement(world, 100, 100, ImageScale::Fit);
        assert_eq!(dest, Rect::new(50.0, 0.0, 100.0, 100.0));
        assert_eq!(src, Rect::new(0.0, 0.0, 1.0, 1.0));
        let (dest, src) = image_placement(world, 100, 100, ImageScale::Crop);
        assert_eq!(dest, world);
        assert!(close(src.w, 1.0) && close(src.h, 0.5) && close(src.y, 0.25) && close(src.x, 0.0));
        let (dest, _) = image_placement(world, 0, 10, ImageScale::Fit);
        assert_eq!(dest, world);
    }

    #[test]
    fn fills_resolve_to_paints_with_opacity_folded_in() {
        let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
        match fill_paint(&Fill::solid(Rgba::rgba(255, 0, 0, 255)), &rect, 0.5) {
            Some(Paint::Solid(c)) => assert!(close(c.a, 0.5) && close(c.r, 1.0)),
            other => panic!("{other:?}"),
        }
        assert!(fill_paint(&Fill::solid(Rgba::rgba(1, 2, 3, 0)), &rect, 1.0).is_none());
        assert!(fill_paint(&Fill::None, &rect, 1.0).is_none());
        let gradient = Fill::LinearGradient {
            angle_deg: 90.0,
            stops: vec![
                GradientStop {
                    pos: 0.0,
                    color: Rgba::BLACK,
                },
                GradientStop {
                    pos: 1.0,
                    color: Rgba::WHITE,
                },
            ],
        };
        match fill_paint(&gradient, &rect, 1.0) {
            Some(Paint::Linear(g)) => {
                assert_eq!(g.stops.len(), 2);
                assert!(close(g.start.y, 0.0) && close(g.end.y, 10.0));
            }
            other => panic!("{other:?}"),
        }
        let single = Fill::LinearGradient {
            angle_deg: 0.0,
            stops: vec![GradientStop {
                pos: 0.0,
                color: Rgba::WHITE,
            }],
        };
        assert!(matches!(
            fill_paint(&single, &rect, 1.0),
            Some(Paint::Solid(_))
        ));
    }

    #[test]
    fn sample_screen_lists_are_balanced_and_ordered() {
        let doc = sample_document().unwrap();
        let list = build(&doc, None);
        assert!(list.clips_balanced());
        assert!(list.warnings.is_empty(), "{:?}", list.warnings);
        let login = id_named(&doc, "Login");
        match &list.items[0] {
            DisplayItem::Fill {
                node,
                shape,
                paint: Paint::Solid(c),
            } => {
                assert_eq!(*node, login);
                assert_eq!(shape.bounds(), Rect::new(0.0, 0.0, 390.0, 844.0));
                assert!(close(c.r, 17.0 / 255.0));
            }
            other => panic!("unexpected first item {other:?}"),
        }
        assert!(
            matches!(list.items[1], DisplayItem::PushClip { .. }),
            "login clips its content"
        );
        let texts = list
            .items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Text { .. }))
            .count();
        // Title, Subtitle, two placeholders, button label, forgot link | Home heading, label, amount, three tabs
        assert_eq!(texts, 6 + 6);
        // a filled+stroked field draws fill before stroke, a button draws fill before its label
        assert_eq!(
            items_of(&list, id_named(&doc, "EmailField")),
            vec!["fill", "stroke"]
        );
        assert_eq!(
            items_of(&list, id_named(&doc, "LoginButton")),
            vec!["fill", "text"]
        );
        let logo = id_named(&doc, "Logo");
        assert!(list.items.iter().any(|i| matches!(i, DisplayItem::Fill { node, shape: Shape::Ellipse { .. }, paint: Paint::Linear(_) } if *node == logo)));
    }

    #[test]
    fn children_are_positioned_in_world_space() {
        let doc = sample_document().unwrap();
        let list = build(&doc, None);
        let card = id_named(&doc, "Card");
        let amount = id_named(&doc, "BalanceAmount");
        assert_eq!(
            world_rect(&doc, card),
            Some(Rect::new(505.0, 200.0, 320.0, 180.0))
        );
        let glyph = list
            .items
            .iter()
            .find_map(|i| match i {
                DisplayItem::Text { node, glyphs, .. } if *node == amount => {
                    glyphs.first().copied()
                }
                _ => None,
            })
            .unwrap();
        // BalanceAmount is at (20,52) inside Card (505,200): its first glyph starts right of x=525
        assert!(glyph.x >= 525.0 && glyph.x < 535.0, "{}", glyph.x);
        assert!(glyph.y > 252.0 && glyph.y < 252.0 + 60.0);
    }

    #[test]
    fn culling_drops_offscreen_screens_but_keeps_overflowing_children() {
        let doc = sample_document().unwrap();
        let everything = build(&doc, None);
        let only_login = build(&doc, Some(Rect::new(0.0, 0.0, 390.0, 844.0)));
        assert!(only_login.items.len() < everything.items.len());
        assert!(only_login.clips_balanced());
        let home = id_named(&doc, "Home");
        assert!(items_of(&only_login, home).is_empty());
        let tiny = build(&doc, Some(Rect::new(-500.0, -500.0, 10.0, 10.0)));
        assert!(tiny.items.is_empty(), "nothing is visible there");

        let mut doc = Document::new("overflow");
        let parent = doc
            .add_node(
                None,
                None,
                Node::frame("P", Rect::new(0.0, 0.0, 100.0, 100.0)).with_solid(Rgba::WHITE),
            )
            .unwrap();
        let child = doc
            .add_node(
                Some(parent),
                None,
                Node::rectangle("C", Rect::new(500.0, 0.0, 50.0, 50.0)).with_solid(Rgba::BLACK),
            )
            .unwrap();
        let list = build(&doc, Some(Rect::new(480.0, 0.0, 100.0, 100.0)));
        assert_eq!(
            items_of(&list, child),
            vec!["fill"],
            "non-clipping parents let children overflow"
        );
        assert!(items_of(&list, parent).is_empty());
    }

    #[test]
    fn opacity_applies_to_own_paint_only() {
        let mut doc = Document::new("opacity");
        let parent = doc
            .add_node(
                None,
                None,
                Node::frame("P", Rect::new(0.0, 0.0, 100.0, 100.0))
                    .with_solid(Rgba::WHITE)
                    .with_opacity(0.5),
            )
            .unwrap();
        doc.add_node(
            Some(parent),
            None,
            Node::rectangle("C", Rect::new(0.0, 0.0, 10.0, 10.0)).with_solid(Rgba::BLACK),
        )
        .unwrap();
        doc.add_node(
            Some(parent),
            None,
            Node::text(
                "T",
                Rect::new(0.0, 20.0, 80.0, 20.0),
                TextData::new("hi", 12.0, Rgba::rgba(255, 255, 255, 128)),
            )
            .with_opacity(0.5),
        )
        .unwrap();
        let list = build(&doc, None);
        let alphas: Vec<f32> = list
            .items
            .iter()
            .filter_map(|i| match i {
                DisplayItem::Fill {
                    paint: Paint::Solid(c),
                    ..
                } => Some(c.a),
                DisplayItem::Text { color, .. } => Some(color.a),
                _ => None,
            })
            .collect();
        assert!(close(alphas[0], 0.5), "parent fill");
        assert!(
            close(alphas[1], 1.0),
            "child is not affected by the parent's opacity"
        );
        assert!(
            close(alphas[2], 128.0 / 255.0 * 0.5),
            "colour alpha and opacity multiply"
        );
    }

    #[test]
    fn hidden_zero_size_and_clip_rules() {
        let mut doc = Document::new("rules");
        let hidden = doc
            .add_node(
                None,
                None,
                Node::frame("H", Rect::new(0.0, 0.0, 50.0, 50.0))
                    .with_solid(Rgba::WHITE)
                    .hidden(),
            )
            .unwrap();
        doc.add_node(
            Some(hidden),
            None,
            Node::rectangle("HC", Rect::new(0.0, 0.0, 5.0, 5.0)).with_solid(Rgba::BLACK),
        )
        .unwrap();
        let empty_clip = doc
            .add_node(
                None,
                None,
                Node::frame("EC", Rect::new(0.0, 0.0, 0.0, 50.0))
                    .with_solid(Rgba::WHITE)
                    .with_clips(true),
            )
            .unwrap();
        doc.add_node(
            Some(empty_clip),
            None,
            Node::rectangle("ECC", Rect::new(0.0, 0.0, 5.0, 5.0)).with_solid(Rgba::BLACK),
        )
        .unwrap();
        let empty_open = doc
            .add_node(
                None,
                None,
                Node::frame("EO", Rect::new(0.0, 0.0, 0.0, 0.0)).with_solid(Rgba::WHITE),
            )
            .unwrap();
        let open_child = doc
            .add_node(
                Some(empty_open),
                None,
                Node::rectangle("EOC", Rect::new(0.0, 0.0, 5.0, 5.0)).with_solid(Rgba::BLACK),
            )
            .unwrap();
        let list = build(&doc, None);
        assert_eq!(list.items.len(), 1, "{:?}", list.items);
        assert_eq!(items_of(&list, open_child), vec!["fill"]);
    }

    #[test]
    fn strokes_and_nodes_with_a_clip_emit_clip_pairs_around_children_only() {
        let mut doc = Document::new("clip");
        let frame = doc
            .add_node(
                None,
                None,
                Node::frame("F", Rect::new(10.0, 10.0, 100.0, 100.0))
                    .with_solid(Rgba::WHITE)
                    .with_stroke(Stroke::new(Rgba::BLACK, 4.0))
                    .with_corner_radius(12.0)
                    .with_clips(true),
            )
            .unwrap();
        doc.add_node(
            Some(frame),
            None,
            Node::rectangle("C", Rect::new(0.0, 0.0, 200.0, 20.0)).with_solid(Rgba::BLACK),
        )
        .unwrap();
        let list = build(&doc, None);
        let kinds: Vec<&str> = list
            .items
            .iter()
            .map(|i| match i {
                DisplayItem::Fill { .. } => "fill",
                DisplayItem::Stroke { .. } => "stroke",
                DisplayItem::PushClip { .. } => "push",
                DisplayItem::PopClip => "pop",
                DisplayItem::Text { .. } => "text",
                DisplayItem::Image(_) => "image",
            })
            .collect();
        assert_eq!(kinds, vec!["fill", "stroke", "push", "fill", "pop"]);
        match &list.items[2] {
            DisplayItem::PushClip {
                shape: Shape::Rect { rect, radius },
            } => {
                assert_eq!(*rect, Rect::new(10.0, 10.0, 100.0, 100.0));
                assert_eq!(*radius, 12.0);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn unknown_fonts_warn_once_and_an_empty_book_warns_instead_of_drawing() {
        // the model refuses image nodes whose asset is missing, so only the font warnings are reachable here
        let mut doc = Document::new("warnings");
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 300.0, 300.0)),
            )
            .unwrap();
        for i in 0..3 {
            let mut text = TextData::new("hello", 14.0, Rgba::WHITE);
            text.font_family = "Comic Sans".to_owned();
            doc.add_node(
                Some(screen),
                None,
                Node::text(
                    format!("T{i}"),
                    Rect::new(0.0, 60.0 + 20.0 * i as f32, 100.0, 20.0),
                    text,
                ),
            )
            .unwrap();
        }
        let list = build(&doc, None);
        assert_eq!(list.warnings.len(), 1, "{:?}", list.warnings);
        assert!(list.warnings[0].contains("Comic Sans"));
        let empty_fonts = build_display_list(
            &doc,
            doc.roots(),
            &FontBook::empty(),
            &SceneOptions::default(),
        );
        assert!(empty_fonts
            .warnings
            .iter()
            .any(|w| w.contains("no usable font")));
        assert!(empty_fonts
            .items
            .iter()
            .all(|i| !matches!(i, DisplayItem::Text { .. })));
    }

    #[test]
    fn text_alignment_reaches_the_glyph_positions() {
        let mut doc = Document::new("align");
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 400.0, 300.0)),
            )
            .unwrap();
        let text =
            TextData::new("MM", 20.0, Rgba::WHITE).align(TextAlignH::Right, TextAlignV::Bottom);
        let id = doc
            .add_node(
                Some(screen),
                None,
                Node::text("T", Rect::new(100.0, 100.0, 200.0, 80.0), text),
            )
            .unwrap();
        let list = build(&doc, None);
        let glyphs = list
            .items
            .iter()
            .find_map(|i| match i {
                DisplayItem::Text { node, glyphs, .. } if *node == id => Some(glyphs.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(glyphs.len(), 2);
        assert!(
            glyphs[0].x > 100.0 + 200.0 - 40.0,
            "right aligned: starts near the right edge"
        );
        assert!(
            glyphs[0].y > 100.0 + 80.0 - 40.0,
            "bottom aligned: baseline near the bottom edge"
        );
    }
}
