//! TonePush's look for fastframe-ui: fastframe's look, coloured from
//! TonePush's palettes and sized to its controls, with the one button
//! fastframe does not draw, the amber gradient that marks the next action.
//!
//! Set once at start-up ([`super::install`]) and its tokens again whenever
//! the appearance changes ([`super::follow`]), keeping the egui style
//! TonePush builds itself.

use std::sync::Arc;

use egui::{Color32, CornerRadius, Pos2, Stroke, Ui, Vec2};
use fastframe_ui::environment::{AlertStyleKey, ButtonStyleKey};
use fastframe_ui::{
    alert_styles, button_styles, AlertConfiguration, AlertLayout, AlertStyle, ButtonConfiguration,
    ButtonStyle, Colors, ControlSizes, Fill, Look, Size, Theme, Tint, Tokens,
};

use super::{alpha, mix, paint, Palette, Weight, DARK, LIGHT, RADIUS_CARD, RADIUS_CONTROL};

/// TonePush's look.
#[must_use]
pub fn look() -> Look {
    let mut look = Look::fastframe()
        .with_theme(theme())
        .replace::<ButtonStyleKey, button_styles::Standard>(Arc::new(Push::Standard))
        .replace::<ButtonStyleKey, button_styles::Outline>(Arc::new(Push::Outline))
        .replace::<ButtonStyleKey, button_styles::Ghost>(Arc::new(Push::Ghost))
        .replace::<AlertStyleKey, alert_styles::Standard>(Arc::new(Banner));
    look.name = "TonePush".to_owned();
    for shape in [&mut look.light, &mut look.dark] {
        shape.radius = f32::from(RADIUS_CONTROL);
        shape.radius_lg = f32::from(RADIUS_CARD);
        shape.font_size = 13.0;
        shape.text_styles = fastframe_ui::TextStyles::for_base_size(13.0);
        // The design's two button heights, 26 and 30, are Small and Medium.
        shape.controls = ControlSizes {
            heights: [22.0, 26.0, 30.0, 34.0],
            paddings: [7.0, 9.0, 12.0, 14.0],
            text_sizes: [11.5, 12.0, 13.0, 14.0],
            icon_sizes: [12.0, 14.0, 15.0, 16.0],
            gaps: [5.0, 6.0, 7.0, 8.0],
        };
    }
    look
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
    let mut c = Colors::from_base_colors(name, p.dark, |base| {
        Some(match base {
            "window" => p.bg,
            "panel" => p.bg,
            "surface" => p.raised,
            "surface_hover" => p.hover,
            "surface_active" => p.pressed,
            "outline" => p.line,
            "text" => p.text,
            "secondary" => p.muted,
            "accent" => p.accent,
            "accent_hover" => p.accent_bright,
            "on_accent" => p.accent_ink,
            "danger" => p.danger,
            "warning" => p.hot,
            "overlay" => p.panel,
            "shadow" => p.scrim,
            _ => return None,
        })
    });
    c.input = p.line_strong;
    c.ring = p.accent_line;
    c.caret = p.accent;
    c.selection = alpha(p.accent, 0.3);
    c.popover = p.panel;
    c.popover_foreground = p.text;
    c.accent = p.hover;
    c.accent_foreground = p.text;
    c.primary = fill(p.accent, p.accent_bright, p.accent, p.accent_ink);
    c.secondary = fill(p.raised, p.hover, p.pressed, p.text);
    c.danger = fill(
        p.danger,
        mix(p.danger, Color32::WHITE, 0.1),
        p.danger,
        Color32::WHITE,
    );
    c.success = fill(p.ok, p.ok, p.ok, Color32::WHITE);
    c.warning = fill(p.hot, p.hot, p.hot, Color32::WHITE);
    c.info = fill(p.info, p.info, p.info, Color32::WHITE);
    c.muted = p.raised;
    c.muted_foreground = p.muted;
    c.progress_bar = p.accent;
    c.slider_bar = p.accent;
    c.slider_thumb = p.text_soft;
    c.switch = p.raised;
    c.switch_thumb = Color32::WHITE;
    c.tab_bar_segmented = p.bg_deep;
    c.tab_active = if p.dark { p.hover } else { p.panel };
    c.tab_foreground = p.muted;
    c.tab_active_foreground = p.text;
    c.group_box = p.panel;
    c.list_hover = p.hover;
    c.list_active = p.hover;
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
        let theme = fastframe_ui::theme(ui.ctx());
        let p = if theme.dark { &DARK } else { &LIGHT };
        let radius = button.corner_radius;
        let s = button.state;
        let live = s.enabled && !s.loading;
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
        super::font(theme.shape.controls.text_size(size), weight)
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
        let p = if fastframe_ui::theme(ui.ctx()).dark {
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
        let theme = fastframe_ui::theme(ui.ctx());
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
