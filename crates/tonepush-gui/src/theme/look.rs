//! TonePush's look for fastframe-ui: fastframe's look, coloured from
//! TonePush's palettes and sized to its controls, with the one button
//! fastframe does not draw, the amber gradient that marks the next action.
//!
//! Set once at start-up ([`super::install`]); fastframe-ui follows the
//! appearance itself, keeping the egui style TonePush builds itself.

use egui::{Color32, CornerRadius, Pos2, Stroke, Ui, Vec2};
use fastframe_ui::{
    alert_styles, button_styles, AlertConfiguration, AlertLayout, AlertStyle, BaseColors,
    ButtonConfiguration, ButtonStyle, Colors, ControlSizes, Fill, KeycapStyle, Look, PerSize, Size,
    Theme, Tint, Tokens, TypeScale,
};

use super::{alpha, mix, paint, Palette, Weight, DARK, LIGHT, RADIUS_CARD, RADIUS_CONTROL};

/// TonePush's look.
#[must_use]
pub fn look() -> Look {
    Look::fastframe()
        .named("TonePush")
        .with_theme(theme())
        .replace(button_styles::Standard, Push::Standard)
        .replace(button_styles::Outline, Push::Outline)
        .replace(button_styles::Ghost, Push::Ghost)
        .replace(alert_styles::Standard, Banner)
        .with_shape(|shape| {
            shape.radius = f32::from(RADIUS_CONTROL);
            shape.radius_lg = f32::from(RADIUS_CARD);
            shape.type_scale = TypeScale::for_base_size(13.0);
            // The design's two button heights, 26 and 30, are Small and Medium.
            shape.controls = ControlSizes {
                heights: PerSize::new(22.0, 26.0, 30.0, 34.0),
                paddings: PerSize::new(7.0, 9.0, 12.0, 14.0),
                text_sizes: PerSize::new(11.5, 12.0, 13.0, 14.0),
                icon_sizes: PerSize::new(12.0, 14.0, 15.0, 16.0),
                gaps: PerSize::new(5.0, 6.0, 7.0, 8.0),
            };
            // Keys sit on raised caps with an edge, their letters semibold.
            shape.keycap = KeycapStyle {
                outline: true,
                weight: Some(Weight::SemiBold),
                ..KeycapStyle::default()
            };
            // The library's table: the pane's rows and header, and cells
            // that draw from their own edges (`crate::table` pads them).
            let row = crate::library_pane::TABLE_ROW;
            let header = crate::library_pane::TABLE_HEADER;
            shape.metrics.table.row_heights = PerSize::new(row, row, row, row);
            shape.metrics.table.header_heights = PerSize::new(header, header, header, header);
            shape.metrics.table.cell_paddings =
                PerSize::new(Vec2::ZERO, Vec2::ZERO, Vec2::ZERO, Vec2::ZERO);
        })
}

/// TonePush's colours, from its dark and light palettes.
#[must_use]
pub fn theme() -> Theme {
    Theme::new("TonePush", colours(&LIGHT), colours(&DARK))
}

fn fill(background: Color32, hover: Color32, active: Color32, foreground: Color32) -> Fill {
    Fill {
        background,
        hover,
        active,
        foreground,
    }
}

fn colours(p: &Palette) -> Colors {
    let name = if p.dark {
        "TonePush Dark"
    } else {
        "TonePush Light"
    };
    let mut c = Colors::from_base(
        name,
        p.dark,
        &BaseColors {
            window: p.bg,
            panel: p.bg,
            surface: p.raised,
            surface_hover: p.hover,
            surface_active: p.pressed,
            outline: p.line,
            text: p.text,
            secondary: p.muted,
            accent: p.accent,
            accent_hover: p.accent_bright,
            on_accent: p.accent_ink,
            danger: p.danger,
            warning: p.hot,
            popover: p.panel,
            scrim: p.scrim,
        },
    );
    c.input = p.line_strong;
    c.ring = p.accent_line;
    c.primary = fill(p.accent, p.accent_bright, p.accent, p.accent_ink);
    c.danger = fill(
        p.danger,
        mix(p.danger, Color32::WHITE, 0.1),
        p.danger,
        Color32::WHITE,
    );
    c.success = fill(p.ok, p.ok, p.ok, Color32::WHITE);
    c.warning = fill(p.hot, p.hot, p.hot, Color32::WHITE);
    c.info = fill(p.info, p.info, p.info, Color32::WHITE);
    c.controls.slider_thumb = p.text_soft;
    c.controls.switch = p.raised;
    c.tab.bar_segmented = p.bg_deep;
    c.tab.active = if p.dark { p.hover } else { p.panel };
    c.tab.foreground = p.muted;
    c.tab.active_foreground = p.text;
    c.group_box.background = p.panel;
    c.list.active = p.hover;
    // A table sits on whatever is behind it, header included.
    c.table.background = Color32::TRANSPARENT;
    c.table.head = Color32::TRANSPARENT;
    c
}

/// TonePush's buttons. Each variant draws what the built-in style of the
/// same name asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Push {
    /// Raised and outlined; the amber gradient for the primary role, red
    /// for a destructive one.
    Standard,
    /// An outline: in red for a destructive action that will still ask.
    Outline,
    /// Text only until hovered.
    Ghost,
}

impl ButtonStyle for Push {
    fn paint(&self, ui: &Ui, button: &ButtonConfiguration<'_>) {
        let theme = fastframe_ui::tokens(ui.ctx());
        let p = if theme.dark { &DARK } else { &LIGHT };
        let radius = button.corner_radius;
        let s = button.state;
        let live = s.enabled && !button.loading;
        let painter = button.painter();
        let corners = button.corners(radius);
        let tint = button.tint.filter(|tint| *tint != Tint::Secondary);
        let ink = if !live {
            p.faint
        } else {
            match (self, tint) {
                (Push::Standard, Some(Tint::Primary)) => p.accent_ink,
                (Push::Standard, Some(_)) => Color32::WHITE,
                (Push::Outline, Some(Tint::Danger)) => p.danger,
                (Push::Ghost, _) if s.hovered || s.selected => p.text,
                (Push::Ghost, _) => p.text_soft,
                _ => p.text,
            }
        };
        if !live {
            match (self, tint) {
                (Push::Standard, Some(Tint::Primary)) => {
                    button.paint_frame(radius, p.raised, Some(p.line));
                }
                (Push::Ghost, _) => {}
                _ => button.paint_frame(radius, Color32::TRANSPARENT, Some(p.line)),
            }
        } else {
            match (self, tint) {
                (Push::Standard, Some(Tint::Primary)) => {
                    primary(painter, button.rect, radius, p, s.hovered, s.pressed);
                }
                (Push::Standard, Some(tint)) => {
                    let colours = tint.fill(&theme);
                    let fill = if s.hovered {
                        colours.hover
                    } else {
                        colours.background
                    };
                    button.paint_frame(radius, fill, Some(colours.background));
                }
                (Push::Standard, None) => {
                    let fill = if s.pressed {
                        p.pressed
                    } else if s.hovered || s.selected {
                        p.hover
                    } else {
                        p.raised
                    };
                    button.paint_frame(radius, fill, Some(p.line_strong));
                }
                (Push::Outline, tint) => {
                    let line = match tint {
                        Some(Tint::Danger) => alpha(p.danger, 0.55),
                        _ => p.line_strong,
                    };
                    let wash = match tint {
                        Some(Tint::Danger) if s.hovered => p.danger_soft,
                        _ if s.hovered => p.raised,
                        _ => Color32::TRANSPARENT,
                    };
                    button.paint_frame(radius, wash, Some(line));
                }
                (Push::Ghost, _) => {
                    if s.pressed || s.selected {
                        painter.rect_filled(button.rect, corners, p.hover);
                    } else if s.hovered {
                        painter.rect_filled(button.rect, corners, p.raised);
                    }
                }
            }
        }
        button.paint_focus_ring(&theme, radius);
        button.paint_content(ui, ink, false);
    }

    fn font(
        &self,
        _ctx: &egui::Context,
        theme: &Tokens,
        size: Size,
        _tint: Option<Tint>,
    ) -> egui::FontId {
        let weight = if *self == Push::Ghost {
            Weight::Medium
        } else {
            Weight::SemiBold
        };
        super::font(theme.shape.controls.text_sizes[size], weight)
    }

    fn seamless_split(&self) -> bool {
        *self == Push::Ghost
    }

    fn split_divider(&self, theme: &Tokens, button: &ButtonConfiguration<'_>) -> Option<Color32> {
        let p = if theme.dark { &DARK } else { &LIGHT };
        match (self, button.tint) {
            (Push::Standard, Some(Tint::Primary)) => {
                Some(Color32::from_rgba_unmultiplied(26, 20, 5, 72))
            }
            (Push::Standard, _) => Some(p.line_strong),
            _ => None,
        }
    }
}

/// The amber gradient of a primary button, its glow under it and a light
/// along its top.
fn primary(
    painter: &egui::Painter,
    rect: egui::Rect,
    radius: f32,
    p: &Palette,
    hovered: bool,
    pressed: bool,
) {
    let deep = Color32::from_rgb(0xd8, 0xa8, 0x3b);
    paint::glow(
        painter,
        rect.shrink2(Vec2::new(10.0, 8.0)),
        radius,
        Vec2::new(0.0, 8.0),
        20.0,
        0.0,
        alpha(deep, if hovered { 0.75 } else { 0.55 }),
    );
    let (top, bottom) = if pressed {
        (deep, deep)
    } else if hovered {
        (p.accent_bright, mix(deep, p.accent_bright, 0.35))
    } else {
        (p.accent_bright, deep)
    };
    paint::gradient_rect(painter, rect, radius, &[(0.0, top), (1.0, bottom)]);
    painter.line_segment(
        [
            Pos2::new(rect.left() + radius, rect.top() + 1.0),
            Pos2::new(rect.right() - radius, rect.top() + 1.0),
        ],
        Stroke::new(1.0, Color32::from_white_alpha(64)),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(radius as u8),
        Stroke::new(1.0, p.accent),
        egui::StrokeKind::Inside,
    );
}

/// TonePush's banner: a card with the mood's colour only in the well
/// behind its icon, a title over a line of explanation.
#[derive(Clone, Copy, Debug)]
pub struct Banner;

/// The ink and the soft well of a tint, as TonePush's moods colour them.
fn mood(p: &Palette, tint: Option<Tint>) -> (Color32, Color32) {
    match tint {
        Some(Tint::Success) => (p.ok, p.ok_soft),
        Some(Tint::Warning) => (p.hot, p.hot_soft),
        Some(Tint::Primary) => (p.accent, p.accent_soft),
        Some(Tint::Info) => (p.info, p.info_soft),
        Some(Tint::Danger) => (p.danger, p.danger_soft),
        Some(Tint::Secondary) | None => (p.text_soft, p.raised),
    }
}

/// How far the icon's well reaches past the icon on each side.
const WELL: f32 = 9.0;

impl AlertStyle for Banner {
    fn layout(&self, ui: &Ui, _tint: Option<Tint>, _size: Size) -> AlertLayout {
        let p = if fastframe_ui::tokens(ui.ctx()).dark {
            &DARK
        } else {
            &LIGHT
        };
        AlertLayout {
            padding: Vec2::new(18.0 + WELL, 16.0 + WELL),
            gap: 14.0 + WELL,
            icon_size: 18.0,
            line_gap: 2.0,
            title_font: super::semibold(14.5),
            message_font: super::regular(12.5),
            title_color: p.text,
            message_color: p.text_soft,
            shows_title: true,
            centred: false,
        }
    }

    fn paint(&self, ui: &Ui, alert: &AlertConfiguration<'_>) {
        let theme = fastframe_ui::tokens(ui.ctx());
        let p = if theme.dark { &DARK } else { &LIGHT };
        let (ink, soft) = mood(p, alert.tint);
        let well = alert.icon_rect.expand(WELL);
        alert.paint_behind(egui::Shape::Vec(vec![
            egui::Shape::rect_filled(alert.rect, CornerRadius::same(RADIUS_CARD), p.panel),
            egui::Shape::rect_stroke(
                alert.rect,
                CornerRadius::same(RADIUS_CARD),
                Stroke::new(1.0, p.line),
                egui::StrokeKind::Inside,
            ),
            egui::Shape::rect_filled(well, CornerRadius::same(10), soft),
        ]));
        alert.paint_icon(ui, ink);
        alert.paint_close(&theme, p.hover, p.muted);
    }
}
