// Rust 2021 | crates/render/src/render.rs | high-level rendering: viewport, single screen, canvas overview, export previews | all targets
use std::fmt;

use pocketframe_core::document::Document;
use pocketframe_core::export::FramePreview;
use pocketframe_core::geometry::{Rect, Size};
use pocketframe_core::node::NodeId;

use crate::camera::{Camera, MIN_ZOOM};
use crate::display::{Color, DisplayList};
use crate::geom::RectExt;
use crate::image::ImageCache;
use crate::overlay::selection_overlay;
use crate::png::PngError;
use crate::raster::{draw_display_list, Pixmap, PixmapError};
use crate::scene::{build_display_list, world_rect, SceneOptions};
use crate::selection::Selection;
use crate::text::FontBook;

/// Canvas colour behind the screens (#1E1E1E). Uncalibrated.
pub const CANVAS_BACKGROUND: Color = Color::new(30.0 / 255.0, 30.0 / 255.0, 30.0 / 255.0, 1.0);
/// Export previews are drawn at this many pixels per design pixel unless asked otherwise.
pub const DEFAULT_PREVIEW_SCALE: f32 = 2.0;
pub const MAX_SCALE: f32 = 16.0;
/// Empty space around the screens in a canvas overview, in design pixels.
const CANVAS_MARGIN: f32 = 40.0;

#[derive(Debug)]
pub enum RenderError {
    InvalidScale(f32),
    /// The id is not a root screen of the document.
    UnknownScreen(NodeId),
    NoScreens,
    Pixmap(PixmapError),
    Png(PngError),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenderError::InvalidScale(scale) => {
                write!(
                    f,
                    "scale {scale} is not usable (allowed: {MIN_ZOOM} to {MAX_SCALE})"
                )
            }
            RenderError::UnknownScreen(id) => write!(f, "{id} is not a screen of this document"),
            RenderError::NoScreens => write!(f, "the document has no screens to draw"),
            RenderError::Pixmap(e) => write!(f, "{e}; try a smaller --scale"),
            RenderError::Png(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for RenderError {}

impl From<PixmapError> for RenderError {
    fn from(e: PixmapError) -> Self {
        RenderError::Pixmap(e)
    }
}

impl From<PngError> for RenderError {
    fn from(e: PngError) -> Self {
        RenderError::Png(e)
    }
}

#[derive(Debug)]
pub struct RenderOutput {
    pub pixmap: Pixmap,
    /// Things the picture does not show faithfully (substituted fonts, undecodable images, ...), once each.
    pub warnings: Vec<String>,
}

impl RenderOutput {
    pub fn encode_png(&self) -> Result<Vec<u8>, PngError> {
        self.pixmap.encode_png()
    }
}

#[derive(Debug, Clone)]
pub struct ViewportRequest<'a> {
    pub camera: Camera,
    /// Device pixels.
    pub width: u32,
    pub height: u32,
    pub background: Color,
    pub selection: Option<&'a Selection>,
    /// Marquee rectangle in world units, while the user drags one.
    pub marquee: Option<Rect>,
    /// Device pixels per logical point; scales selection outlines and handles.
    pub dpr: f32,
}

/// What the editor shows: every screen that intersects the viewport, then the selection overlay.
pub fn render_viewport(
    doc: &Document,
    request: &ViewportRequest<'_>,
    fonts: &FontBook,
) -> Result<RenderOutput, RenderError> {
    let overlay = request
        .selection
        .map(|selection| {
            selection_overlay(
                doc,
                selection,
                &request.camera,
                request.dpr,
                request.marquee,
            )
        })
        .or_else(|| {
            request.marquee.map(|marquee| {
                selection_overlay(
                    doc,
                    &Selection::new(),
                    &request.camera,
                    request.dpr,
                    Some(marquee),
                )
            })
        });
    render_roots(
        doc,
        doc.roots(),
        &request.camera,
        request.width,
        request.height,
        Some(request.background),
        overlay,
        fonts,
    )
}

/// One screen at `scale` device pixels per design pixel, on a transparent background (screens
/// normally paint their own).
pub fn render_screen(
    doc: &Document,
    screen: NodeId,
    scale: f32,
    fonts: &FontBook,
) -> Result<RenderOutput, RenderError> {
    check_scale(scale)?;
    if !doc.roots().contains(&screen) {
        return Err(RenderError::UnknownScreen(screen));
    }
    let rect = world_rect(doc, screen).ok_or(RenderError::UnknownScreen(screen))?;
    let (width, height) = pixel_size(rect.w, rect.h, scale);
    let camera = Camera {
        x: rect.x,
        y: rect.y,
        zoom: scale,
    };
    render_roots(doc, &[screen], &camera, width, height, None, None, fonts)
}

/// All screens side by side on the canvas background, with a margin.
pub fn render_canvas(
    doc: &Document,
    scale: f32,
    fonts: &FontBook,
) -> Result<RenderOutput, RenderError> {
    check_scale(scale)?;
    let bounds = doc
        .roots()
        .iter()
        .filter_map(|id| world_rect(doc, *id))
        .filter(|r| r.is_finite())
        .reduce(|a, b| a.union(&b))
        .ok_or(RenderError::NoScreens)?
        .inflate(CANVAS_MARGIN);
    let (width, height) = pixel_size(bounds.w, bounds.h, scale);
    let camera = Camera {
        x: bounds.x,
        y: bounds.y,
        zoom: scale,
    };
    render_roots(
        doc,
        doc.roots(),
        &camera,
        width,
        height,
        Some(CANVAS_BACKGROUND),
        None,
        fonts,
    )
}

#[derive(Debug)]
pub struct PreviewSet {
    pub previews: Vec<FramePreview>,
    pub warnings: Vec<String>,
}

/// PNG of each requested screen, ready for `pocketframe_core::export::write_bundle`.
pub fn frame_previews(
    doc: &Document,
    screens: &[NodeId],
    scale: f32,
    fonts: &FontBook,
) -> Result<PreviewSet, RenderError> {
    let mut previews = Vec::with_capacity(screens.len());
    let mut warnings: Vec<String> = Vec::new();
    for &screen in screens {
        let output = render_screen(doc, screen, scale, fonts)?;
        previews.push(FramePreview {
            screen,
            png: output.encode_png()?,
        });
        for warning in output.warnings {
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
    }
    Ok(PreviewSet { previews, warnings })
}

fn check_scale(scale: f32) -> Result<(), RenderError> {
    if scale.is_finite() && (MIN_ZOOM..=MAX_SCALE).contains(&scale) {
        Ok(())
    } else {
        Err(RenderError::InvalidScale(scale))
    }
}

fn pixel_size(width: f32, height: f32, scale: f32) -> (u32, u32) {
    let to_pixels = |v: f32| (v * scale).ceil().clamp(1.0, 1.0e6) as u32;
    (to_pixels(width), to_pixels(height))
}

fn scene_in_view(
    doc: &Document,
    roots: &[NodeId],
    camera: &Camera,
    width: u32,
    height: u32,
    fonts: &FontBook,
) -> DisplayList {
    let visible = camera.visible_world_rect(Size::new(width as f32, height as f32));
    build_display_list(
        doc,
        roots,
        fonts,
        &SceneOptions {
            cull: Some(visible.inflate(1.0)),
        },
    )
}

/// The screens a `width` x `height` viewport shows, without any selection chrome. Cheap compared to
/// drawing it: an editor can compare it with the list it drew last and skip the drawing.
pub fn viewport_scene(
    doc: &Document,
    camera: &Camera,
    width: u32,
    height: u32,
    fonts: &FontBook,
) -> DisplayList {
    scene_in_view(doc, doc.roots(), camera, width, height, fonts)
}

/// Draws a [`viewport_scene`] into `pixmap` (its size is the viewport), replacing what was there.
/// `background` should be opaque.
pub fn draw_scene(
    pixmap: &mut Pixmap,
    doc: &Document,
    list: &DisplayList,
    camera: &Camera,
    background: Color,
    fonts: &FontBook,
) {
    pixmap.clear(background);
    let mut images = ImageCache::new(doc);
    draw_display_list(pixmap, list, camera, fonts, &mut images);
}

#[allow(clippy::too_many_arguments)]
fn render_roots(
    doc: &Document,
    roots: &[NodeId],
    camera: &Camera,
    width: u32,
    height: u32,
    background: Option<Color>,
    overlay: Option<DisplayList>,
    fonts: &FontBook,
) -> Result<RenderOutput, RenderError> {
    let mut pixmap = Pixmap::new(width, height)?;
    if let Some(color) = background {
        pixmap.clear(color);
    }
    let list = scene_in_view(doc, roots, camera, width, height, fonts);
    let mut images = ImageCache::new(doc);
    draw_display_list(&mut pixmap, &list, camera, fonts, &mut images);
    if let Some(overlay) = overlay {
        draw_display_list(&mut pixmap, &overlay, &Camera::IDENTITY, fonts, &mut images);
    }
    let mut warnings = list.warnings;
    for warning in images.take_warnings() {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
    Ok(RenderOutput { pixmap, warnings })
}

#[cfg(all(test, feature = "bundled-fonts"))]
mod tests {
    use super::*;
    use crate::png::{decode_png, encode_png};
    use pocketframe_core::color::Rgba;
    use pocketframe_core::node::{ImageData, ImageScale, Node};
    use pocketframe_core::sample::{sample_document, HOME_SCREEN, LOGIN_SCREEN};

    fn id_named(doc: &Document, name: &str) -> NodeId {
        doc.preorder()
            .into_iter()
            .find(|id| doc.node(*id).is_some_and(|n| n.name == name))
            .unwrap_or_else(|| panic!("no node named {name}"))
    }

    fn rgba(out: &RenderOutput, x: u32, y: u32) -> [u8; 4] {
        out.pixmap.pixel_rgba8(x, y)
    }

    fn near(actual: [u8; 4], expected: [u8; 4], tolerance: i32) -> bool {
        actual
            .iter()
            .zip(expected)
            .all(|(a, e)| (i32::from(*a) - i32::from(e)).abs() <= tolerance)
    }

    #[test]
    fn login_screen_pixels_match_the_design() {
        let doc = sample_document().unwrap();
        let fonts = FontBook::bundled();
        let login = id_named(&doc, LOGIN_SCREEN);
        let out = render_screen(&doc, login, 1.0, &fonts).unwrap();
        assert_eq!((out.pixmap.width(), out.pixmap.height()), (390, 844));
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        // screen fill #11111B
        assert_eq!(rgba(&out, 5, 5), [0x11, 0x11, 0x1B, 255]);
        // button fill #89B4FA, away from its label and its rounded corners
        let button = doc.node(id_named(&doc, "LoginButton")).unwrap().rect;
        let (bx, by) = (button.x as u32 + 20, button.y as u32 + 8);
        assert_eq!(rgba(&out, bx, by), [0x89, 0xB4, 0xFA, 255]);
        // email field: fill #1E1E2E inside, 1 px stroke #313244 on the top edge row, rounded corner outside
        let field = doc.node(id_named(&doc, "EmailField")).unwrap().rect;
        assert_eq!(
            rgba(&out, field.x as u32 + 150, field.y as u32 + 26),
            [0x1E, 0x1E, 0x2E, 255]
        );
        assert_eq!(
            rgba(&out, field.x as u32 + 150, field.y as u32),
            [0x31, 0x32, 0x44, 255]
        );
        assert_eq!(
            rgba(&out, field.x as u32, field.y as u32),
            [0x11, 0x11, 0x1B, 255],
            "outside the 12 px corner"
        );
        // logo: diagonal gradient #89B4FA -> #CBA6F7, so the centre is the mean of both
        let logo = doc.node(id_named(&doc, "Logo")).unwrap().rect;
        let centre = rgba(&out, (logo.x + 48.0) as u32, (logo.y + 48.0) as u32);
        assert!(near(centre, [0xAA, 0xAD, 0xF8, 255], 3), "{centre:?}");
        assert_eq!(
            rgba(&out, logo.x as u32 + 1, logo.y as u32 + 1),
            [0x11, 0x11, 0x1B, 255],
            "outside the circle"
        );
    }

    #[test]
    fn text_pixels_use_the_text_colour_and_stay_inside_their_box() {
        let doc = sample_document().unwrap();
        let fonts = FontBook::bundled();
        let out = render_screen(&doc, id_named(&doc, LOGIN_SCREEN), 1.0, &fonts).unwrap();
        let title = doc.node(id_named(&doc, "Title")).unwrap().rect;
        let (x0, y0) = (title.x as u32, title.y as u32);
        let mut ink = 0;
        let mut solid = 0;
        let mut outside = 0;
        for y in 0..844_u32 {
            for x in 0..390_u32 {
                let p = rgba(&out, x, y);
                let covered = p != [0x11, 0x11, 0x1B, 255];
                let in_box = x >= x0 && x < x0 + 342 && y + 4 >= y0 && y < y0 + 34 + 4;
                if covered && in_box {
                    ink += 1;
                    if near(p, [0xCD, 0xD6, 0xF4, 255], 2) {
                        solid += 1;
                    }
                }
                if covered && y >= y0 + 4 && y < y0 + 34 && (x < x0 || x >= x0 + 342) {
                    outside += 1;
                }
            }
        }
        assert!(ink > 300, "the title has ink: {ink}");
        assert!(
            solid > 100,
            "fully covered pixels carry the exact text colour: {solid}"
        );
        assert_eq!(
            outside, 0,
            "nothing of the title leaks left or right of its box"
        );
    }

    #[test]
    fn scale_two_doubles_the_resolution_and_round_trips_through_png() {
        let doc = sample_document().unwrap();
        let fonts = FontBook::bundled();
        let home = id_named(&doc, HOME_SCREEN);
        let out = render_screen(&doc, home, 2.0, &fonts).unwrap();
        assert_eq!((out.pixmap.width(), out.pixmap.height()), (780, 1688));
        let png = out.encode_png().unwrap();
        let decoded = decode_png(&png).unwrap();
        assert_eq!((decoded.width, decoded.height), (780, 1688));
        assert_eq!(decoded.rgba, out.pixmap.to_rgba8());
        // the add button is a pink circle: its centre pixel is #F38BA8
        let add = doc.node(id_named(&doc, "AddButton")).unwrap().rect;
        let centre = rgba(
            &out,
            ((add.x + 28.0) * 2.0) as u32,
            ((add.y + 28.0) * 2.0) as u32,
        );
        assert_eq!(centre, [0xF3, 0x8B, 0xA8, 255]);
    }

    #[test]
    fn canvas_overview_shows_both_screens_on_the_canvas_colour() {
        let doc = sample_document().unwrap();
        let fonts = FontBook::bundled();
        let out = render_canvas(&doc, 0.5, &fonts).unwrap();
        // bounds 0..860 x 0..844 plus 40 margin on every side
        assert_eq!((out.pixmap.width(), out.pixmap.height()), (470, 462));
        assert_eq!(rgba(&out, 2, 2), [30, 30, 30, 255]);
        assert_eq!(
            rgba(&out, 20 + 50, 20 + 50),
            [0x11, 0x11, 0x1B, 255],
            "inside Login"
        );
        let gap_x = 20 + (390.0 + 40.0) as u32 / 2;
        assert_eq!(
            rgba(&out, gap_x, 200),
            [30, 30, 30, 255],
            "between the screens"
        );
        assert!(render_canvas(&Document::new("empty"), 1.0, &fonts).is_err());
    }

    #[test]
    fn viewport_draws_the_selection_overlay_on_top() {
        let doc = sample_document().unwrap();
        let fonts = FontBook::bundled();
        let card = id_named(&doc, "Card");
        let selection = Selection::from_ids([card]);
        let request = ViewportRequest {
            camera: Camera::new(440.0, -20.0, 1.0),
            width: 460,
            height: 500,
            background: CANVAS_BACKGROUND,
            selection: Some(&selection),
            marquee: None,
            dpr: 1.0,
        };
        let out = render_viewport(&doc, &request, &fonts).unwrap();
        // card is at world (505,200): screen (65,220); its top edge carries the 1.5 px accent outline
        let top_edge = rgba(&out, 150, 220);
        assert!(near(top_edge, [13, 153, 255, 255], 70), "{top_edge:?}");
        // a corner handle (white square with accent border) sits on the card's top-left corner
        assert_eq!(rgba(&out, 65, 220), [255, 255, 255, 255]);
        // without a selection the same pixel is card fill / screen fill, not the accent
        let plain = render_viewport(
            &doc,
            &ViewportRequest {
                selection: None,
                ..request.clone()
            },
            &fonts,
        )
        .unwrap();
        assert_ne!(rgba(&plain, 65, 220), [255, 255, 255, 255]);
        // marquee tints what is below it
        let marquee = render_viewport(
            &doc,
            &ViewportRequest {
                selection: None,
                marquee: Some(Rect::new(480.0, 30.0, 100.0, 60.0)),
                ..request
            },
            &fonts,
        )
        .unwrap();
        assert_ne!(rgba(&marquee, 60, 70), rgba(&plain, 60, 70));
    }

    #[test]
    fn invalid_requests_are_errors_not_panics() {
        let doc = sample_document().unwrap();
        let fonts = FontBook::bundled();
        let login = id_named(&doc, LOGIN_SCREEN);
        for scale in [f32::NAN, 0.0, -1.0, 100.0, f32::INFINITY] {
            assert!(matches!(
                render_screen(&doc, login, scale, &fonts),
                Err(RenderError::InvalidScale(_))
            ));
        }
        assert!(matches!(
            render_screen(&doc, NodeId(9999), 1.0, &fonts),
            Err(RenderError::UnknownScreen(_))
        ));
        let child = id_named(&doc, "Logo");
        assert!(matches!(
            render_screen(&doc, child, 1.0, &fonts),
            Err(RenderError::UnknownScreen(_))
        ));
        // 390x844 at 16x is 83 megapixels
        assert!(matches!(
            render_screen(&doc, login, 16.0, &fonts),
            Err(RenderError::Pixmap(PixmapError::TooLarge))
        ));
        let message = render_screen(&doc, login, 16.0, &fonts)
            .unwrap_err()
            .to_string();
        assert!(message.contains("--scale"), "{message}");
    }

    #[test]
    fn frame_previews_are_pngs_in_the_requested_order() {
        let doc = sample_document().unwrap();
        let fonts = FontBook::bundled();
        let (login, home) = (id_named(&doc, LOGIN_SCREEN), id_named(&doc, HOME_SCREEN));
        let set = frame_previews(&doc, &[home, login], 1.0, &fonts).unwrap();
        assert_eq!(set.previews.len(), 2);
        assert_eq!(set.previews[0].screen, home);
        assert_eq!(set.previews[1].screen, login);
        for preview in &set.previews {
            assert_eq!(
                pocketframe_core::assets::ImageFormat::sniff(&preview.png),
                Some(pocketframe_core::assets::ImageFormat::Png)
            );
            let image = decode_png(&preview.png).unwrap();
            assert_eq!((image.width, image.height), (390, 844));
        }
        assert!(set.warnings.is_empty());
        assert!(frame_previews(&doc, &[home, NodeId(77)], 1.0, &fonts).is_err());
    }

    fn doc_with_image(width: u32, height: u32, color: [u8; 4], node: Node) -> (Document, NodeId) {
        let mut doc = Document::new("img");
        let pixels: Vec<u8> = (0..width * height).flat_map(|_| color).collect();
        doc.import_asset("flat.png", encode_png(width, height, &pixels).unwrap())
            .unwrap();
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 60.0, 60.0)),
            )
            .unwrap();
        doc.add_node(Some(screen), None, node).unwrap();
        (doc, screen)
    }

    #[test]
    fn images_follow_their_scale_mode_tint_opacity_and_corner_mask() {
        let fonts = FontBook::bundled();
        let flat = [200_u8, 100, 50, 255];
        let render = |node: Node| {
            let (doc, screen) = doc_with_image(8, 4, flat, node);
            render_screen(&doc, screen, 1.0, &fonts).unwrap()
        };
        let mut image = ImageData::new("flat.png");

        image.scale = ImageScale::Fit; // 2:1 picture inside a 40x40 node: 40x20, centred vertically
        let fit = render(Node::image(
            "I",
            Rect::new(10.0, 10.0, 40.0, 40.0),
            image.clone(),
        ));
        assert_eq!(
            rgba(&fit, 30, 15),
            [0, 0, 0, 0],
            "letterbox above the picture (rows 10..20)"
        );
        assert_eq!(rgba(&fit, 30, 20), flat, "first picture row");
        assert_eq!(rgba(&fit, 30, 39), flat, "last picture row");
        assert_eq!(
            rgba(&fit, 30, 45),
            [0, 0, 0, 0],
            "letterbox below (rows 40..50)"
        );

        image.scale = ImageScale::Crop;
        let crop = render(Node::image(
            "I",
            Rect::new(10.0, 10.0, 40.0, 40.0),
            image.clone(),
        ));
        assert_eq!(rgba(&crop, 30, 12), flat);
        assert_eq!(rgba(&crop, 11, 48), flat);
        assert_eq!(rgba(&crop, 5, 30), [0, 0, 0, 0]);

        image.scale = ImageScale::Stretch;
        let rounded = render(
            Node::image("I", Rect::new(10.0, 10.0, 40.0, 40.0), image.clone())
                .with_corner_radius(20.0),
        );
        assert_eq!(rgba(&rounded, 30, 30), flat);
        assert_eq!(
            rgba(&rounded, 10, 10),
            [0, 0, 0, 0],
            "the corner mask clips the picture"
        );

        let tinted = ImageData {
            tint: Some(Rgba::rgb(255, 0, 0)),
            ..image.clone()
        };
        let out = render(Node::image("I", Rect::new(10.0, 10.0, 40.0, 40.0), tinted));
        assert_eq!(
            rgba(&out, 30, 30),
            [200, 0, 0, 255],
            "tint multiplies the channels"
        );

        let faded =
            render(Node::image("I", Rect::new(10.0, 10.0, 40.0, 40.0), image).with_opacity(0.5));
        let p = rgba(&faded, 30, 30);
        assert!(near(p, [200, 100, 50, 128], 1), "{p:?}");
    }

    #[test]
    fn undecodable_images_become_placeholders_with_a_warning() {
        let mut doc = Document::new("jpeg");
        let jpeg: Vec<u8> = vec![
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00,
            0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x08, 0x00,
            0x08, 0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9,
        ];
        doc.import_asset("photo.jpg", jpeg).unwrap();
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 40.0, 40.0)),
            )
            .unwrap();
        doc.add_node(
            Some(screen),
            None,
            Node::image(
                "I",
                Rect::new(5.0, 5.0, 30.0, 30.0),
                ImageData::new("photo.jpg"),
            ),
        )
        .unwrap();
        let out = render_screen(&doc, screen, 1.0, &FontBook::bundled()).unwrap();
        assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
        assert!(out.warnings[0].contains("photo.jpg"));
        let p = rgba(&out, 20, 20);
        assert!(
            near(p, [140, 140, 148, 255], 1),
            "placeholder grey, got {p:?}"
        );
    }
}
