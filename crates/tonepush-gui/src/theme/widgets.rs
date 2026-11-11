//! The components every page is built from, as the design draws them: buttons,
//! icon buttons, segmented controls, chips, tags, LEDs, captions, cards,
//! banners, progress bars, steppers, dialogs, menu rows, tabs, knobs and the
//! footswitch a block's on/off is drawn as.

use std::sync::Arc;

use egui::{Color32, CornerRadius, Galley, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};
use fastframe_ui::MenuUi;

use super::paint;
use super::*;

fn layout(ui: &Ui, text: &str, font: egui::FontId, colour: Color32) -> Arc<Galley> {
    ui.painter().layout_no_wrap(text.to_owned(), font, colour)
}

/// One line of text that fits `width`, ending in an ellipsis where it had to
/// be cut. egui does the cutting, in the one layout it would run anyway.
fn layout_within(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    colour: Color32,
    width: f32,
) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, colour);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}

/// `text` as it fits `width` on one line: whole, or cut short and ending in
/// an ellipsis. fastframe-ui lays a button's label out again, unwrapped, so
/// the cut is made in the text it is handed.
fn fit(ui: &Ui, text: &str, font: egui::FontId, width: f32) -> String {
    let galley = layout_within(ui, text, font, Color32::PLACEHOLDER, width);
    if !galley.elided {
        return text.to_owned();
    }
    let kept = galley
        .rows
        .first()
        .map_or(0, |row| row.glyphs.len().saturating_sub(1));
    text.chars()
        .take(kept)
        .chain(std::iter::once('\u{2026}'))
        .collect()
}

fn centred_galley(ui: &Ui, galley: Arc<Galley>, left: f32, centre_y: f32) {
    let pos = Pos2::new(left, centre_y - galley.size().y / 2.0);
    ui.painter().galley(pos, galley, Color32::PLACEHOLDER);
}

// ---------------------------------------------------------------------------
// Buttons

/// What a button is for, which is what it looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// The amber gradient: the one next action on a surface.
    Primary,
    /// Raised, outlined: everything else a person might press.
    Secondary,
    /// Text only, until hovered.
    Ghost,
    /// Filled red: a destructive confirmation.
    Danger,
    /// Outlined red: a destructive action that will still ask.
    DangerLine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// 26 points.
    Small,
    /// 30 points.
    Medium,
}

impl Size {
    fn fastframe(self) -> fastframe_ui::Size {
        match self {
            Size::Small => fastframe_ui::Size::Small,
            Size::Medium => fastframe_ui::Size::Medium,
        }
    }

    fn font(self) -> f32 {
        match self {
            Size::Small => 12.0,
            Size::Medium => 13.0,
        }
    }
}

/// An icon of TonePush's set, as an image fastframe-ui tints.
fn image(icon: Icon) -> egui::Image<'static> {
    egui::Image::new(icon.uri())
}

/// The room a trailing chevron takes after a label.
const TRAILING: f32 = 18.0;

/// A button: label, optional icon and keyboard hint, in one of the tones,
/// drawn by fastframe-ui in TonePush's look.
#[must_use]
pub struct Button<'a> {
    label: &'a str,
    icon: Option<Icon>,
    trailing: Option<Icon>,
    hint: Option<&'a str>,
    tone: Tone,
    size: Size,
    enabled: bool,
    min_width: f32,
    max_width: Option<f32>,
}

impl<'a> Button<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            icon: None,
            trailing: None,
            hint: None,
            tone: Tone::Secondary,
            size: Size::Medium,
            enabled: true,
            min_width: 0.0,
            max_width: None,
        }
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub fn primary(self) -> Self {
        self.tone(Tone::Primary)
    }

    pub fn ghost(self) -> Self {
        self.tone(Tone::Ghost)
    }

    pub fn danger(self) -> Self {
        self.tone(Tone::Danger)
    }

    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    pub fn small(self) -> Self {
        self.size(Size::Small)
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// An icon after the label: a dropdown's chevron.
    pub fn trailing(mut self, icon: Icon) -> Self {
        self.trailing = Some(icon);
        self
    }

    /// The shortcut, in a quieter voice after the label.
    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = Some(hint);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = width;
        self
    }

    /// The widest the button may grow. A label that does not fit is cut
    /// short with an ellipsis instead of pushing the button past this.
    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = Some(width);
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let Button {
            label,
            icon,
            trailing,
            hint,
            tone,
            size,
            enabled,
            min_width,
            max_width,
        } = self;
        let weight = if tone == Tone::Ghost {
            Weight::Medium
        } else {
            Weight::SemiBold
        };
        let label_font = font(size.font(), weight);
        // Everything but the label keeps its size, so a label that would
        // push the button past its limit is what gives way.
        let shortened = max_width.filter(|_| !label.is_empty()).map(|max| {
            let controls = fastframe_ui::tokens(ui.ctx()).shape.controls;
            let mut rest = controls.paddings[size.fastframe()] * 2.0;
            if icon.is_some() {
                rest += controls.icon_sizes[size.fastframe()] + controls.gaps[size.fastframe()];
            }
            if let Some(hint) = hint {
                rest += 5.0
                    + layout(ui, hint, medium(11.0), Color32::PLACEHOLDER)
                        .size()
                        .x;
            }
            if trailing.is_some() {
                rest +=
                    TRAILING - 3.0 + layout(ui, " ", medium(11.0), Color32::PLACEHOLDER).size().x;
            }
            fit(ui, label, label_font.clone(), (max - rest).max(0.0))
        });
        let label = shortened.as_deref().unwrap_or(label);
        // fastframe-ui's button takes one text and no trailing icon: the
        // hint rides in the label's layout, and room is left after it for
        // the chevron, painted over the button once it is drawn.
        let text: egui::WidgetText = if hint.is_some() || trailing.is_some() || max_width.is_some()
        {
            let format = |font_id| egui::TextFormat::simple(font_id, Color32::PLACEHOLDER);
            let mut job = egui::text::LayoutJob::default();
            job.append(label, 0.0, format(label_font));
            if let Some(hint) = hint {
                job.append(hint, 5.0, format(medium(11.0)));
            }
            if trailing.is_some() {
                job.append(" ", TRAILING - 3.0, format(medium(11.0)));
            }
            job.into()
        } else {
            label.into()
        };
        let mut button = if label.is_empty() {
            fastframe_ui::Button::icon_only(image(icon.unwrap_or(Icon::Ellipsis)))
        } else {
            let mut button = fastframe_ui::Button::new(text);
            if let Some(icon) = icon {
                button = button.icon(image(icon));
            }
            button
        };
        button = match tone {
            Tone::Primary => button.role(fastframe_ui::ButtonRole::Primary),
            Tone::Secondary => button,
            Tone::Ghost => button.style(&fastframe_ui::button_styles::Ghost),
            Tone::Danger => button.role(fastframe_ui::ButtonRole::Destructive),
            Tone::DangerLine => button
                .role(fastframe_ui::ButtonRole::Destructive)
                .style(&fastframe_ui::button_styles::Outline),
        };
        let response = ui.add(
            button
                .size(size.fastframe())
                .disabled(!enabled)
                .min_width(min_width),
        );
        if let Some(trailing) = trailing {
            let ink = if !enabled {
                faint()
            } else if tone == Tone::Primary {
                accent_ink()
            } else {
                text_soft()
            };
            let padding = fastframe_ui::tokens(ui.ctx()).shape.controls.paddings[size.fastframe()];
            let centre = Pos2::new(
                response.rect.right() - padding - TRAILING / 2.0 + 3.0,
                response.rect.center().y,
            );
            paint_icon(ui, trailing, centre, 12.0, ink);
        }
        response
    }
}

/// A primary button split in two: the action, with its key, and a chevron
/// that opens its other choices, which `menu` draws. `choices` is what
/// assistive technology calls the chevron. Answers the action's response
/// and what the menu answered while open.
///
/// fastframe-ui gives the menu an id of its own, so a `menu` id is not the
/// one to open: the chevron, found by `choices`, opens it.
pub fn split_button<R>(
    ui: &mut Ui,
    label: &str,
    choices: &str,
    hint: Option<&str>,
    enabled: bool,
    menu: fastframe_ui::Menu,
    content: impl FnOnce(&mut fastframe_ui::MenuUi<'_>) -> R,
) -> (Response, Option<R>) {
    let text: egui::WidgetText = match hint {
        Some(hint) => {
            let format = |font_id| egui::TextFormat::simple(font_id, Color32::PLACEHOLDER);
            let mut job = egui::text::LayoutJob::default();
            job.append(label, 0.0, format(semibold(13.0)));
            job.append(hint, 5.0, format(medium(11.0)));
            job.into()
        }
        None => label.into(),
    };
    // fastframe-ui lays the halves out in a row as wide as all the room
    // left, which at the end of a right-to-left row is the whole bar: give
    // it only its own width, the label's and hint's, the padding and the
    // chevron's square.
    let mut width = layout(ui, label, semibold(13.0), faint()).size().x + 2.0 * 12.0 + 30.0;
    if let Some(hint) = hint {
        width += 5.0 + layout(ui, hint, medium(11.0), faint()).size().x;
    }
    ui.allocate_ui_with_layout(
        Vec2::new(width.ceil(), 30.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            let shown = fastframe_ui::DropdownButton::split(fastframe_ui::Button::primary(text))
                .menu(menu)
                .menu_label(choices)
                .disabled(!enabled)
                .show(ui, content);
            (shown.response, shown.inner)
        },
    )
    .inner
}

/// A frameless square button with an icon in it: muted at rest, raised under
/// the pointer, filled when it is a toggle that is on.
#[must_use]
pub struct IconButton {
    icon: Icon,
    side: f32,
    on: bool,
    enabled: bool,
}

impl IconButton {
    pub fn new(icon: Icon) -> Self {
        Self {
            icon,
            side: 28.0,
            on: false,
            enabled: true,
        }
    }

    /// The 24-point form, for lists and section headers.
    pub fn small(mut self) -> Self {
        self.side = 24.0;
        self
    }

    /// A side of its own. fastframe-ui sizes the button by its control
    /// size, so this picks the nearest; the glyph follows the size.
    pub fn side(mut self, side: f32, _glyph: f32) -> Self {
        self.side = side;
        self
    }

    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let size = if self.side <= 23.0 {
            fastframe_ui::Size::XSmall
        } else {
            fastframe_ui::Size::Small
        };
        ui.add(
            fastframe_ui::Button::icon_only(image(self.icon))
                .style(&fastframe_ui::button_styles::Ghost)
                .size(size)
                .selected(self.on)
                .disabled(!self.enabled),
        )
    }
}
// ---------------------------------------------------------------------------
// Segmented controls

/// One segment: a label, and a quieter number before it ("1 Verse") or a
/// count after it ("Tones 248").
pub struct Segment<'a> {
    pub label: &'a str,
    pub prefix: Option<String>,
    pub suffix: Option<String>,
    pub icon: Option<Icon>,
}

impl<'a> Segment<'a> {
    pub fn new(label: &'a str) -> Self {
        Segment {
            label,
            prefix: None,
            suffix: None,
            icon: None,
        }
    }

    pub fn prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = Some(prefix.into());
        self
    }

    pub fn suffix(mut self, suffix: impl Into<String>) -> Self {
        self.suffix = Some(suffix.into());
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// What a segmented control was asked this frame.
#[derive(Default)]
pub struct Segmented {
    pub clicked: Option<usize>,
    pub secondary: Option<usize>,
    pub response: Option<Response>,
}

/// A row of segments on a sunken track, the chosen one raised: fastframe-ui's
/// segmented tab bar. `fill` makes every segment the same width across the
/// room it is given.
pub fn segmented(
    ui: &mut Ui,
    id: &str,
    segments: &[Segment<'_>],
    selected: Option<usize>,
    fill: bool,
) -> Segmented {
    // Nothing chosen is an index past the end, which the bar draws unlit.
    let mut chosen = selected.unwrap_or(usize::MAX);
    let tabs = segments.iter().map(|segment| {
        // A tab has no quieter prefix: the number leads the label.
        let label = match &segment.prefix {
            Some(prefix) => format!("{prefix} {}", segment.label),
            None => segment.label.to_owned(),
        };
        let mut tab = fastframe_ui::Tab::new(label);
        if let Some(suffix) = &segment.suffix {
            tab = tab.suffix(suffix.clone());
        }
        if let Some(icon) = segment.icon {
            tab = tab.icon(image(icon));
        }
        tab
    });
    let mut bar = fastframe_ui::TabBar::new(ui.scope_id().with(id), &mut chosen)
        .style(&fastframe_ui::tab_bar_styles::Segmented)
        .tabs(tabs);
    if fill {
        bar = bar.fill();
    }
    let shown = bar.show(ui);
    Segmented {
        clicked: shown.changed.then_some(chosen),
        secondary: shown.secondary_clicked,
        response: Some(shown.response),
    }
}
// ---------------------------------------------------------------------------
// Chips, tags, LEDs and captions

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Neutral,
    Ok,
    Hot,
    Accent,
    Info,
    Danger,
    Ghost,
}

impl Mood {
    /// Ink and fill.
    fn colours(self) -> (Color32, Color32, Option<Color32>) {
        match self {
            Mood::Neutral => (text_soft(), raised(), Some(line())),
            Mood::Ghost => (text_soft(), Color32::TRANSPARENT, Some(line())),
            Mood::Ok => (ok(), ok_soft(), None),
            Mood::Hot => (hot(), hot_soft(), None),
            Mood::Accent => (accent(), accent_soft(), None),
            Mood::Info => (info(), info_soft(), None),
            Mood::Danger => (danger(), danger_soft(), None),
        }
    }

    /// The solid colour of the mood.
    #[must_use]
    pub fn ink(self) -> Color32 {
        self.colours().0
    }

    /// The fastframe-ui tint of the mood; none for the neutral ones.
    fn tint(self) -> Option<fastframe_ui::Tint> {
        use fastframe_ui::Tint;
        match self {
            Mood::Neutral | Mood::Ghost => None,
            Mood::Ok => Some(Tint::Success),
            Mood::Hot => Some(Tint::Warning),
            Mood::Accent => Some(Tint::Primary),
            Mood::Info => Some(Tint::Info),
            Mood::Danger => Some(Tint::Danger),
        }
    }

    /// The tinted well behind the mood's icon.
    #[must_use]
    pub fn soft(self) -> Color32 {
        match self {
            Mood::Neutral | Mood::Ghost => raised(),
            other => other.colours().1,
        }
    }
}

/// A small label in a mood: "Edited", "Matches the pedal", "6 slots differ".
#[must_use]
pub struct Chip<'a> {
    text: &'a str,
    mood: Mood,
    icon: Option<Icon>,
    dot: bool,
    height: f32,
    outline: Option<Color32>,
    spinner: bool,
}

impl<'a> Chip<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            mood: Mood::Neutral,
            icon: None,
            dot: false,
            height: 20.0,
            outline: None,
            spinner: false,
        }
    }

    /// A line around it, as the audition bar's Playing has.
    pub fn outline(mut self, colour: Color32) -> Self {
        self.outline = Some(colour);
        self
    }

    /// A turning arc in the icon's place, for work under way.
    pub fn spinner(mut self) -> Self {
        self.spinner = true;
        self
    }

    pub fn mood(mut self, mood: Mood) -> Self {
        self.mood = mood;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A dot before the text, in the chip's ink.
    pub fn dot(mut self) -> Self {
        self.dot = true;
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let (ink, fill, stroke) = self.mood.colours();
        let galley = layout(ui, self.text, semibold(11.0), ink);
        let mut width = 14.0 + galley.size().x;
        if self.icon.is_some() || self.spinner {
            width += 12.0 + 5.0;
        }
        if self.dot {
            width += 6.0 + 5.0;
        }
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(width, self.height), Sense::click());
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            painter.rect(
                rect,
                CornerRadius::same(RADIUS_CHIP),
                fill,
                self.outline
                    .or(stroke)
                    .map_or(Stroke::NONE, |colour| Stroke::new(1.0, colour)),
                egui::StrokeKind::Inside,
            );
            let mut x = rect.left() + 7.0;
            let y = rect.center().y;
            if self.dot {
                painter.circle_filled(Pos2::new(x + 3.0, y), 3.0, ink);
                x += 11.0;
            }
            if self.spinner {
                paint::spinner(ui, Pos2::new(x + 6.0, y), 4.5, ink);
                x += 17.0;
            } else if let Some(icon) = self.icon {
                paint_icon(ui, icon, Pos2::new(x + 6.0, y), 12.0, ink);
                x += 17.0;
            }
            centred_galley(ui, galley, x, y);
        }
        response
    }
}

/// What a tag carries before its text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    /// A footswitch's LED, in the colour it lights; `None` when it is dark.
    Led(Option<Color32>),
    Icon(Icon),
}

/// A tag: what drives a control ("FS1" with its LED, "EXP 1", a camera for
/// snapshots), 18 points, hung on a tile's edge or set in a row.
#[derive(Clone, Copy, Debug)]
pub struct Tag<'a> {
    pub text: &'a str,
    pub mark: Option<Mark>,
    /// The quieter form set inside cards and rows.
    pub inset: bool,
    /// The dashed OFF tag of a bypassed tile.
    pub off: bool,
}

impl<'a> Tag<'a> {
    pub fn new(text: &'a str) -> Self {
        Tag {
            text,
            mark: None,
            inset: false,
            off: false,
        }
    }

    pub fn led(text: &'a str, colour: Option<Color32>) -> Self {
        Tag {
            mark: Some(Mark::Led(colour)),
            ..Tag::new(text)
        }
    }

    pub fn icon(icon: Icon) -> Self {
        Tag {
            mark: Some(Mark::Icon(icon)),
            ..Tag::new("")
        }
    }

    pub fn inset(mut self) -> Self {
        self.inset = true;
        self
    }

    pub fn off() -> Self {
        Tag {
            off: true,
            ..Tag::new("OFF")
        }
    }

    fn galley(&self, ui: &Ui) -> Option<Arc<Galley>> {
        if self.text.is_empty() {
            return None;
        }
        let (font, em, ink) = if self.off {
            (bold(9.5), 0.06, muted())
        } else {
            (bold(10.0), 0.02, text_soft())
        };
        Some(
            ui.painter()
                .layout_job(paint::spaced(self.text, font, ink, em)),
        )
    }

    /// How much room it takes.
    pub fn size(&self, ui: &Ui) -> Vec2 {
        let mut width = 10.0;
        let galley = self.galley(ui);
        if let Some(galley) = &galley {
            width += galley.size().x;
        }
        match self.mark {
            Some(Mark::Led(_)) => width += 6.0 + if galley.is_some() { 4.0 } else { 0.0 },
            Some(Mark::Icon(_)) => width += 11.0 + if galley.is_some() { 4.0 } else { 0.0 },
            None => {}
        }
        Vec2::new(width.max(18.0), 18.0)
    }

    /// Paint it at `rect` without allocating: tags hang outside their tile.
    pub fn paint(&self, ui: &Ui, rect: Rect) {
        let painter = ui.painter();
        if self.off {
            painter.rect_filled(rect, CornerRadius::same(RADIUS_CHIP), tile_off());
            paint::dashed_rect(
                painter,
                rect.shrink(0.5),
                f32::from(RADIUS_CHIP),
                Stroke::new(1.0, faint()),
                2.0,
                2.0,
            );
        } else {
            let (fill, stroke) = if self.inset {
                (raised(), line())
            } else {
                (panel(), line_strong())
            };
            painter.rect(
                rect,
                CornerRadius::same(RADIUS_CHIP),
                fill,
                Stroke::new(1.0, stroke),
                egui::StrokeKind::Inside,
            );
        }
        let galley = self.galley(ui);
        let mut content = galley.as_ref().map_or(0.0, |galley| galley.size().x);
        match self.mark {
            Some(Mark::Led(_)) => content += 6.0 + if galley.is_some() { 4.0 } else { 0.0 },
            Some(Mark::Icon(_)) => content += 11.0 + if galley.is_some() { 4.0 } else { 0.0 },
            None => {}
        }
        let mut x = rect.center().x - content / 2.0;
        let y = rect.center().y;
        match self.mark {
            Some(Mark::Led(colour)) => {
                paint_led(painter, Pos2::new(x + 3.0, y), 3.0, colour);
                x += 10.0;
            }
            Some(Mark::Icon(icon)) => {
                paint_icon(ui, icon, Pos2::new(x + 5.5, y), 11.0, text_soft());
                x += 15.0;
            }
            None => {}
        }
        if let Some(galley) = galley {
            centred_galley(ui, galley, x, y);
        }
    }
}

/// A device marker: which pedal a tone is for, as one two-part chip, the
/// family ("HX", "PRO") then the model ("Stomp", "Effects") or a PRO's
/// firmware generation ("2.x"). Solid when the pedal connected plays the
/// tone; dashed and faint when it does not. `model` empty keeps the family
/// alone, as the smallest window does.
#[derive(Clone, Copy, Debug)]
pub struct Marker<'a> {
    pub family: &'a str,
    pub model: &'a str,
    pub solid: bool,
}

impl<'a> Marker<'a> {
    pub fn new(family: &'a str, model: &'a str) -> Self {
        Marker {
            family,
            model,
            solid: true,
        }
    }

    pub fn solid(mut self, solid: bool) -> Self {
        self.solid = solid;
        self
    }

    fn font(&self) -> f32 {
        10.5
    }

    fn galleys(&self, ui: &Ui) -> (Arc<Galley>, Option<Arc<Galley>>) {
        let (family_ink, model_ink) = if self.solid {
            (text_soft(), muted())
        } else {
            (faint(), faint())
        };
        let family = ui.painter().layout_job(paint::spaced(
            self.family,
            bold(self.font()),
            family_ink,
            0.05,
        ));
        let model = (!self.model.is_empty())
            .then(|| layout(ui, self.model, medium(self.font()), model_ink));
        (family, model)
    }

    /// How much room it takes.
    pub fn size(&self, ui: &Ui) -> Vec2 {
        let (family, model) = self.galleys(ui);
        let mut width = family.size().x + if model.is_some() { 10.0 } else { 12.0 };
        if let Some(model) = &model {
            width += 1.0 + model.size().x + 11.0;
        }
        Vec2::new(width, 18.0)
    }

    /// Paint it in `rect` without allocating.
    pub fn paint(&self, ui: &Ui, rect: Rect) {
        let painter = ui.painter();
        let (family, model) = self.galleys(ui);
        let radius = CornerRadius::same(5);
        let split = rect.left() + family.size().x + if model.is_some() { 10.0 } else { 12.0 };
        if self.solid {
            painter.rect_filled(
                Rect::from_min_max(rect.min, Pos2::new(split, rect.bottom())),
                CornerRadius {
                    nw: 5,
                    sw: 5,
                    ne: if model.is_some() { 0 } else { 5 },
                    se: if model.is_some() { 0 } else { 5 },
                },
                raised(),
            );
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, line_strong()),
                egui::StrokeKind::Inside,
            );
            if model.is_some() {
                painter.vline(
                    split + 0.5,
                    (rect.top() + 1.0)..=(rect.bottom() - 1.0),
                    Stroke::new(1.0, line()),
                );
            }
        } else {
            paint::dashed_rect(
                painter,
                rect.shrink(0.5),
                4.5,
                Stroke::new(1.0, line_strong()),
                3.0,
                2.0,
            );
            if model.is_some() {
                let mut y = rect.top() + 2.0;
                while y < rect.bottom() - 2.0 {
                    painter.vline(
                        split + 0.5,
                        y..=(y + 2.0).min(rect.bottom() - 2.0),
                        Stroke::new(1.0, line()),
                    );
                    y += 4.0;
                }
            }
        }
        let y = rect.center().y;
        let family_left = rect.left() + if model.is_some() { 5.0 } else { 6.0 };
        centred_galley(ui, family, family_left, y);
        if let Some(model) = model {
            centred_galley(ui, model, split + 1.0 + 5.0, y);
        }
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let size = self.size(ui);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        if ui.is_rect_visible(rect) {
            self.paint(ui, rect);
        }
        response
    }
}

/// A footswitch LED: lit in its colour with a glow, or a dark ring.
pub fn paint_led(painter: &egui::Painter, centre: Pos2, radius: f32, colour: Option<Color32>) {
    match colour {
        Some(colour) => {
            painter.circle_filled(centre, radius + 4.0, alpha(colour, 0.12));
            painter.circle_filled(centre, radius + 2.0, alpha(colour, 0.22));
            painter.circle_filled(centre, radius, colour);
        }
        None => {
            painter.circle_stroke(centre, radius - 0.5, Stroke::new(1.5, faint()));
        }
    }
}

/// A section caption: capitals, letter-spaced, in the muted ink.
pub fn caption(ui: &mut Ui, text: &str) -> Response {
    let job = paint::spaced(&text.to_uppercase(), semibold(CAPTION), muted(), 0.07);
    let galley = ui.painter().layout_job(job);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, Color32::PLACEHOLDER);
    response
}

/// Text in one font and colour, allocated where the layout puts it.
pub fn label(ui: &mut Ui, text: &str, font: egui::FontId, colour: Color32) -> Response {
    ui.add(egui::Label::new(egui::RichText::new(text).font(font).color(colour)).selectable(false))
}

/// The same, truncated with an ellipsis to the room it is given.
pub fn label_truncated(ui: &mut Ui, text: &str, font: egui::FontId, colour: Color32) -> Response {
    ui.add(
        egui::Label::new(egui::RichText::new(text).font(font).color(colour))
            .selectable(false)
            .truncate(),
    )
}

// ---------------------------------------------------------------------------
// Surfaces

/// A card: the panel fill, a hairline edge, 14-point corners.
pub fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(panel())
        .stroke(Stroke::new(1.0, line()))
        .corner_radius(CornerRadius::same(RADIUS_CARD))
}

/// A banner: fastframe-ui's alert in the mood's colour, with a title, a line
/// of explanation and room for actions under it.
pub fn banner(
    ui: &mut Ui,
    mood: Mood,
    icon: Icon,
    title: &str,
    body: &str,
    actions: impl FnOnce(&mut Ui),
) -> Response {
    let mut alert = fastframe_ui::Alert::new(body)
        .title(title)
        .icon(image(icon));
    if let Some(tint) = mood.tint() {
        alert = alert.tint(tint);
    }
    alert
        .show_with_actions(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            actions(ui);
        })
        .response
}

/// A progress bar across the room it is given, in amber unless a mood says.
/// fastframe-ui sizes its bar itself; `height` above 6 points asks for its
/// large one.
pub fn progress(ui: &mut Ui, fraction: f32, height: f32, mood: Option<Mood>) -> Response {
    let mut bar = fastframe_ui::Progress::new().value(fraction.clamp(0.0, 1.0) * 100.0);
    if let Some(mood) = mood {
        bar = bar.color(mood.ink());
    }
    if height > 6.0 {
        bar = bar.large();
    }
    ui.add(bar)
}

/// Where a step of a sequence stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepState {
    Done,
    Now,
    Failed,
    Waiting,
}

/// A row of numbered steps joined by lines, across the room it is given:
/// fastframe-ui's stepper, on the step under way.
pub fn stepper(ui: &mut Ui, steps: &[(&str, StepState)]) -> Response {
    let mut current = steps
        .iter()
        .position(|(_, state)| matches!(state, StepState::Now | StepState::Failed))
        .unwrap_or_else(|| {
            steps
                .iter()
                .position(|(_, state)| *state == StepState::Waiting)
                .unwrap_or(steps.len())
        });
    let items = steps.iter().map(|(label, state)| {
        fastframe_ui::StepperItem::new(*label).failed(*state == StepState::Failed)
    });
    ui.add(
        fastframe_ui::Stepper::new(&mut current)
            .items(items)
            .completed_checks(true)
            .disabled(true),
    )
}

// ---------------------------------------------------------------------------
// Dialogs

/// A dialog over a dimmed window: fastframe-ui's, holding a title, one line
/// of explanation, a body, and a footer with a note and the actions, the
/// confirming one last. Returns what the contents return, and whether Escape
/// or a click outside asked to close it.
pub fn dialog<R>(
    ctx: &egui::Context,
    id: &str,
    width: f32,
    contents: impl FnOnce(&mut Ui) -> R,
) -> (R, bool) {
    let mut open = true;
    let mut contents = Some(contents);
    let mut inner = None;
    let shown = fastframe_ui::Dialog::new(id)
        .width(width)
        .padding(0.0)
        .close_button(false)
        // In the middle of the window, where 0.12.2's dialogs sat, rather
        // than fastframe's tenth of the way down.
        .centered()
        .show(ctx, &mut open, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            inner = contents.take().map(|contents| contents(ui));
        });
    let close = shown.closed || !open;
    match (inner, contents) {
        (Some(inner), _) => (inner, close),
        // fastframe-ui's dialog may skip its body for a frame (while it
        // fades out); the callers want an answer every frame, so the body
        // is drawn where nobody sees it.
        (None, Some(contents)) => {
            let mut hidden = Ui::new(
                ctx.clone(),
                egui::Id::unique(id).with("closing"),
                egui::UiBuilder::new().invisible(),
            );
            (contents(&mut hidden), true)
        }
        (None, None) => unreachable!("the body ran or is still here"),
    }
}

/// A dialog's title and its one line of explanation.
pub fn dialog_header(ui: &mut Ui, title: &str, explanation: Option<&str>) {
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 24,
            right: 24,
            top: 22,
            bottom: 4,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.add(
                egui::Label::new(
                    egui::RichText::new(title)
                        .font(semibold(18.0))
                        .color(text()),
                )
                .wrap(),
            );
            if let Some(explanation) = explanation {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(explanation)
                            .font(regular(BODY))
                            .color(text_soft()),
                    )
                    .wrap(),
                );
            }
        });
}

/// A dialog's body, padded as the design pads it.
pub fn dialog_body<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 24,
            right: 24,
            top: 14,
            bottom: 18,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            contents(ui)
        })
        .inner
}

/// One outcome of a write, counted: "4 presets replaced: 02B, 05A".
pub struct Outcome {
    pub icon: Icon,
    pub count: String,
    pub sentence: String,
    /// A count that is nothing to worry about, in the quieter ink.
    pub quiet: bool,
}

/// The outcomes of a write, in a framed list.
pub fn outcomes(ui: &mut Ui, rows: &[Outcome]) {
    egui::Frame::new()
        .fill(bg())
        .stroke(Stroke::new(1.0, line()))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(0, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            for row in rows {
                ui.horizontal(|ui| {
                    ui.set_min_height(32.0);
                    ui.add_space(14.0);
                    let (icon, _) = ui.allocate_exact_size(Vec2::new(22.0, 20.0), Sense::hover());
                    // What is lost reads as such: an emptied slot's bin is red.
                    let ink = if row.icon == Icon::Remove {
                        danger()
                    } else {
                        muted()
                    };
                    paint_icon(ui, row.icon, icon.center(), 15.0, ink);
                    ui.add_space(12.0);
                    let count = layout(
                        ui,
                        &row.count,
                        semibold(14.0),
                        if row.quiet { muted() } else { text() },
                    );
                    let (slot, _) = ui.allocate_exact_size(Vec2::new(34.0, 20.0), Sense::hover());
                    let width = count.size().x;
                    centred_galley(ui, count, slot.right() - width, slot.center().y);
                    ui.add_space(12.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&row.sentence)
                                .font(regular(BODY))
                                .color(text_soft()),
                        )
                        .truncate(),
                    );
                });
            }
        });
}

/// A dialog's footer: a note on the left and the actions on the right.
///
/// The actions are laid out from the right edge, so `actions` adds the
/// confirming one first and Cancel after it; on screen they read Cancel, then
/// the action named by its outcome, last. The note takes whatever room the
/// actions leave.
pub fn dialog_footer<R>(ui: &mut Ui, note: &str, actions: impl FnOnce(&mut Ui) -> R) -> R {
    let top = ui.cursor().top();
    let full = ui.max_rect();
    ui.painter()
        .hline(full.x_range(), top, Stroke::new(1.0, line()));
    egui::Frame::new()
        .fill(mix(panel(), bg(), 0.55))
        .corner_radius(CornerRadius {
            nw: 0,
            ne: 0,
            sw: RADIUS_DIALOG,
            se: RADIUS_DIALOG,
        })
        .inner_margin(egui::Margin::symmetric(24, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // One row tall: a dialog's body is offered all the window's
            // height, which a right-to-left layout would fill.
            let row = Vec2::new(ui.available_width(), 30.0);
            let layout = egui::Layout::right_to_left(egui::Align::Center);
            ui.allocate_ui_with_layout(row, layout, |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let inner = actions(ui);
                if !note.is_empty() {
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), 30.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(note).font(regular(12.0)).color(muted()),
                                )
                                .wrap(),
                            );
                        },
                    );
                }
                inner
            })
            .inner
        })
        .inner
}

// ---------------------------------------------------------------------------
// Menus

/// The menu every TonePush menu is: fastframe-ui's, `width` points wide.
pub fn menu(width: f32) -> fastframe_ui::Menu {
    fastframe_ui::Menu::new().min_width(width).max_width(width)
}

/// A menu's header: what it acts on, and a quieter aside. fastframe-ui's
/// menus have one muted heading row, so both go in it.
pub fn menu_header(ui: &mut MenuUi<'_>, title: &str, aside: Option<&str>) {
    ui.header(title, aside);
    ui.separator();
}

fn menu_row<'a>(
    icon: Option<Icon>,
    text_: &'a str,
    hint: Option<impl Into<std::borrow::Cow<'a, str>>>,
) -> fastframe_ui::MenuItem<'a> {
    let mut item = fastframe_ui::MenuItem::new(text_);
    if let Some(icon) = icon {
        item = item.icon(image(icon));
    }
    if let Some(hint) = hint {
        item = item.shortcut_text(hint);
    }
    item
}

/// One row: an icon, the label, and a right-aligned hint.
/// A row whose hint is its keys, drawn on a keycap. fastframe-ui draws a
/// row's shortcut on one keycap, so several keys share it: "Ctrl+Enter".
fn keyed_row<'a>(icon: Option<Icon>, text_: &'a str, keys: &[&str]) -> fastframe_ui::MenuItem<'a> {
    if keys.is_empty() {
        menu_row(icon, text_, None::<&str>)
    } else {
        menu_row(icon, text_, Some(keys.join("+"))).keycap()
    }
}

pub fn menu_item(
    ui: &mut MenuUi<'_>,
    icon: Option<Icon>,
    text_: &str,
    hint: Option<&str>,
) -> Response {
    ui.add(menu_row(icon, text_, hint))
}

/// The last row of a menu, in red: the destructive action.
pub fn menu_danger(ui: &mut MenuUi<'_>, icon: Icon, text_: &str) -> Response {
    ui.add(menu_row(Some(icon), text_, None::<&str>).destructive())
}

/// The destructive row with its shortcut at its right.
pub fn menu_danger_keyed(ui: &mut MenuUi<'_>, icon: Icon, text_: &str, keys: &[&str]) -> Response {
    ui.add(keyed_row(Some(icon), text_, keys).destructive())
}

/// A row that cannot be chosen right now, still saying what it would do.
pub fn menu_disabled(
    ui: &mut MenuUi<'_>,
    icon: Option<Icon>,
    text_: &str,
    hint: Option<&str>,
) -> Response {
    ui.add(menu_row(icon, text_, hint).disabled(true))
}

/// A menu row with its shortcut at its right, on a keycap: "Ctrl+Enter".
pub fn menu_keyed(
    ui: &mut MenuUi<'_>,
    icon: Option<Icon>,
    text_: &str,
    keys: &[&str],
    enabled: bool,
) -> Response {
    ui.add(keyed_row(icon, text_, keys).disabled(!enabled))
}

/// A row that opens a submenu at its side: an icon, the label and a
/// chevron. The submenu's rows are drawn by `content`; answers what it
/// answered while open.
pub fn menu_submenu<R>(
    ui: &mut MenuUi<'_>,
    icon: Icon,
    text_: &str,
    content: impl FnOnce(&mut MenuUi<'_>) -> R,
) -> Option<R> {
    ui.submenu(menu_row(Some(icon), text_, None::<&str>), content)
        .inner
}

/// A row's right-click menu that the keyboard opens too (Shift F10):
/// at the pointer for a right-click, under the row's start for a key.
/// fastframe-ui's context menu, which opens on Shift F10 itself while the
/// row has the focus; `by_key` opens it when the app read the key.
pub fn context_menu_or_key(
    response: &Response,
    by_key: bool,
    width: f32,
    content: impl FnOnce(&mut MenuUi<'_>),
) {
    let id = response.id.with("tonepush-context-menu");
    if by_key {
        fastframe_ui::Menu::open_from_keyboard_at(
            &response.ctx,
            id,
            response.rect.left_bottom() + Vec2::new(28.0, 2.0),
        );
    }
    menu(width).id(id).show_context(response, content);
}

/// A few quiet sentences at the foot of a menu, saying what its choices do,
/// under a line of their own. fastframe-ui draws a separator only before a
/// row, so a note after one would lose it.
pub fn menu_note(ui: &mut MenuUi<'_>, words: &str) {
    let ui = ui.ui();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 13.0), Sense::hover());
    ui.painter().hline(
        (rect.left() + 4.0)..=(rect.right() - 4.0),
        rect.center().y,
        Stroke::new(1.0, line()),
    );
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 10,
            right: 10,
            top: 2,
            bottom: 6,
        })
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(words)
                        .font(regular(12.0))
                        .color(muted()),
                )
                .wrap(),
            );
        });
}

/// Keys as caps, allocated in a row: fastframe-ui's.
pub fn keycaps(ui: &mut Ui, keys: &[&str]) -> Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for key in keys {
            ui.add(fastframe_ui::Kbd::new(*key));
        }
    })
    .response
}

/// A hairline between groups of menu rows.
pub fn menu_separator(ui: &mut MenuUi<'_>) {
    ui.separator();
}

// ---------------------------------------------------------------------------
// Tabs

/// A row of page tabs with an underline under the chosen one: fastframe-ui's
/// underlined tab bar. Returns the one clicked.
pub fn tabs(ui: &mut Ui, tabs: &[(&str, Option<String>)], selected: usize) -> Option<usize> {
    let mut chosen = selected;
    let shown = fastframe_ui::TabBar::new(ui.scope_id().with("page-tabs"), &mut chosen)
        .style(&fastframe_ui::tab_bar_styles::Underline)
        .tabs(tabs.iter().map(|(name, count)| {
            let tab = fastframe_ui::Tab::new(*name);
            match count {
                Some(count) => tab.suffix(count.clone()),
                None => tab,
            }
        }))
        .show(ui);
    shown.changed.then_some(chosen)
}

// ---------------------------------------------------------------------------
// Toggles

/// A two-state switch: fastframe-ui's, lit in the accent.
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    ui.add(
        fastframe_ui::Toggle::without_label(on)
            .style(&fastframe_ui::toggle_styles::Switch)
            .small(),
    )
}

/// A two-state toggle on the pedal's own controls, 34 by 20 points: a pill
/// filled in the block's `colour` with the knob at the right when on, raised
/// with the knob at the left when off. fastframe-ui's switch lights only in
/// the theme's tints, so the category colours keep this one.
pub fn toggle(ui: &mut Ui, on: &mut bool, colour: Color32) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(34.0, 20.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let y = rect.center().y;
        if *on {
            painter.rect_filled(rect, CornerRadius::same(10), colour);
            painter.circle_filled(Pos2::new(rect.right() - 10.0, y), 7.0, Color32::WHITE);
        } else {
            painter.rect(
                rect,
                CornerRadius::same(10),
                raised(),
                Stroke::new(1.0, line_strong()),
                egui::StrokeKind::Inside,
            );
            painter.circle_filled(Pos2::new(rect.left() + 10.0, y), 7.0, muted());
        }
    }
    response
}

/// A slider `width` points wide: fastframe-ui's, to whole steps of `step`;
/// the response is changed when it moved. `name` is what assistive
/// technology announces, the setting it changes.
pub fn slider(
    ui: &mut Ui,
    name: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    width: f32,
) -> Response {
    let mut slider = fastframe_ui::Slider::new(value, range)
        .length(width)
        .label(name);
    if step > 0.0 {
        slider = slider.step(step);
    }
    ui.add(slider)
}

/// A checkbox and its label: fastframe-ui's. The label toggles it too.
pub fn checkbox(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    ui.add(
        fastframe_ui::Toggle::new(on, label)
            .style(&fastframe_ui::toggle_styles::Checkbox)
            .small(),
    )
}

// ---------------------------------------------------------------------------
// Fields

/// A search field, `width` points: fastframe-ui's, with a magnifier and the
/// hint until something is typed. Returns the text edit's response.
pub fn search_field(ui: &mut Ui, id: &str, query: &mut String, hint: &str, width: f32) -> Response {
    fastframe_ui::Input::search(query)
        .id_salt(id)
        .placeholder(hint)
        .width(width)
        .show(ui)
        .response
}

// ---------------------------------------------------------------------------
// Knobs and switches

/// How a knob responds to a vertical drag: 200 points sweeps the range, and
/// Shift makes it ten times finer, as Ableton Live and Cubase do.
#[must_use]
pub fn knob_drag_delta(delta_y: f32, span: f32, fine: bool) -> f32 {
    let scale = if fine { 0.1 } else { 1.0 };
    -delta_y / 200.0 * span * scale
}

/// A rotary knob, `diameter` points across, drawn as the design draws one: a
/// 270° track from the lower left, the value arc over it in the block's
/// category colour, a tick at the default (the double-click target), and a
/// shaded face with a pointer. Dragging vertically turns it.
pub fn dial(
    ui: &mut Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    diameter: f32,
    colour: Color32,
    default: Option<f32>,
) -> Response {
    let (rect, mut response) =
        ui.allocate_exact_size(Vec2::splat(diameter), Sense::click_and_drag());
    let (min, max) = (*range.start(), *range.end());
    let span = max - min;
    let continuous = response.id.with("continuous knob value");
    if response.drag_started() {
        ui.data_mut(|data| data.insert_temp(continuous, *value));
    }
    if response.dragged() && span.abs() > f32::EPSILON {
        // The unrounded value is kept between frames so a stepped parameter
        // can still be moved by Shift-drag's fine steps.
        let fine = ui.input(|input| input.modifiers.shift);
        let delta = knob_drag_delta(response.drag_delta().y, span, fine);
        let before = *value;
        let next = ui.data_mut(|data| {
            let held = data.get_temp::<f32>(continuous).unwrap_or(*value);
            let next = (held + delta).clamp(min.min(max), max.max(min));
            data.insert_temp(continuous, next);
            next
        });
        *value = next;
        if (*value - before).abs() > f32::EPSILON {
            response.mark_changed();
        }
    }
    if response.drag_stopped() {
        ui.data_mut(|data| data.remove_temp::<f32>(continuous));
    }
    if ui.is_rect_visible(rect) {
        let fraction = |v: f32| {
            if span.abs() > f32::EPSILON {
                ((v - min) / span).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        paint_dial(
            ui.painter(),
            rect,
            fraction(*value),
            default.map(fraction),
            colour,
            response.hovered() || response.dragged(),
        );
    }
    response
}

/// Paint a knob's face into `rect` at `fraction` of its travel.
pub fn paint_dial(
    painter: &egui::Painter,
    rect: Rect,
    fraction: f32,
    default: Option<f32>,
    colour: Color32,
    lit: bool,
) {
    const START: f32 = std::f32::consts::PI * 0.75;
    const SWEEP: f32 = std::f32::consts::PI * 1.5;
    let size = rect.width().min(rect.height());
    let centre = rect.center();
    let radius = size / 2.0 - 2.5;
    let track = Stroke::new(if size < 30.0 { 2.0 } else { 3.0 }, line_strong());
    paint::arc(painter, centre, radius, START, SWEEP, track);
    if fraction > 0.002 {
        paint::arc(
            painter,
            centre,
            radius,
            START,
            SWEEP * fraction,
            Stroke::new(track.width, colour),
        );
    }
    if let Some(default) = default {
        let angle = START + SWEEP * default;
        let direction = Vec2::angled(angle);
        paint::rounded_line(
            painter,
            centre + direction * (radius + 3.0),
            centre + direction * (radius + 6.0),
            Stroke::new(1.4, faint()),
        );
    }
    let face = (radius - if size < 30.0 { 5.0 } else { 7.5 }).max(4.0);
    let p = palette();
    painter.circle_filled(centre + Vec2::new(0.0, 1.5), face + 0.5, p.knob_shadow);
    paint::gradient_circle(painter, centre, face, p.knob_top, p.knob_bottom);
    painter.circle_stroke(
        centre,
        face,
        Stroke::new(
            1.0,
            if lit {
                line_strong().lerp_to_gamma(text(), 0.25)
            } else {
                p.knob_edge
            },
        ),
    );
    let direction = Vec2::angled(START + SWEEP * fraction);
    paint::rounded_line(
        painter,
        centre + direction * (face * 0.22),
        centre + direction * (face * 0.8),
        Stroke::new(if size < 30.0 { 1.6 } else { 2.2 }, text()),
    );
}

/// A block's on/off drawn as the footswitch your foot presses: the pedal's
/// LED ring, lit in `led` with a glow when on and dashed when off, around a
/// stomp button. `diameter` is the knob size it sits beside.
pub fn paint_footswitch(
    painter: &egui::Painter,
    rect: Rect,
    on: bool,
    led: Color32,
    hovered: bool,
) {
    let size = rect.width().min(rect.height());
    let centre = rect.center();
    let radius = size / 2.0 - 3.0;
    if on {
        painter.circle_stroke(centre, radius + 1.0, Stroke::new(7.0, alpha(led, 0.22)));
        painter.circle_stroke(centre, radius, Stroke::new(2.6, led));
    } else {
        paint::dashed_circle(painter, centre, radius, Stroke::new(1.6, faint()), 3.0, 3.0);
    }
    painter.circle(
        centre,
        (radius - 6.0).max(2.0),
        bg_deep(),
        Stroke::new(1.0, line_strong()),
    );
    let p = palette();
    let button = (radius - 10.0).max(2.0);
    paint::radial_circle(painter, centre, button, p.switch_top, p.switch_bottom, 0.24);
    painter.circle_stroke(
        centre,
        button,
        Stroke::new(
            1.0,
            if hovered {
                line_strong().lerp_to_gamma(text(), 0.3)
            } else {
                p.switch_edge
            },
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::{knob_drag_delta, slider, split_button};
    use egui_kittest::kittest::Queryable;

    #[test]
    fn a_slider_is_announced_by_the_setting_it_changes() {
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(300.0, 60.0))
            .build_ui_state(
                |ui, value: &mut f32| {
                    slider(ui, "Tempo", value, 40.0..=240.0, 1.0, 200.0);
                },
                120.0,
            );
        // The harness's accessibility check fails a run with an unnamed
        // widget, and the slider is found by its name.
        harness.run();
        harness.get_by_label("Tempo");
    }

    #[test]
    fn a_split_buttons_chevron_is_named_and_opens_its_menu() {
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(400.0, 300.0))
            .build_ui(|ui| {
                // Its fonts and look apply from the pass after.
                if ui.ctx().cumulative_pass_nr() == 0 {
                    crate::theme::install(ui.ctx(), crate::theme::Appearance::Dark);
                    return;
                }
                split_button(
                    ui,
                    "Keep",
                    "Other ways to keep",
                    Some("Enter"),
                    true,
                    crate::theme::menu(200.0),
                    |ui| {
                        crate::theme::menu_item(ui, None, "In another slot", None);
                    },
                );
            });
        harness.run_steps(2);
        assert!(harness.query_by_label("In another slot").is_none());
        harness.get_by_label("Other ways to keep").click();
        harness.run_steps(2);
        harness.get_by_label("In another slot");
    }

    /// A menu button sits in a column beside other controls, so a long name
    /// has to shorten rather than widen the button over its neighbours.
    #[test]
    fn a_button_with_a_width_limit_shortens_its_label_to_fit() {
        use egui_kittest::Harness;
        let long = "Very Long Impulse Response Name That Exceeds Width";
        let mut checked = false;
        let mut harness = Harness::builder()
            .with_size(egui::vec2(400.0, 100.0))
            .build_ui(|ui| {
                // The editor's type is bound from the pass after it is
                // installed.
                if ui.ctx().cumulative_pass_nr() == 0 {
                    super::super::install(ui.ctx(), super::super::Appearance::Dark);
                    return;
                }
                let button = |label: &'static str| {
                    super::Button::new(label)
                        .small()
                        .trailing(super::Icon::ChevronDown)
                };
                let limited = button(long).min_width(64.0).max_width(64.0).show(ui);
                assert_eq!(limited.rect.width(), 64.0);
                // Without a limit the same label takes the room it wants, and
                // a label that fits is left alone by one.
                assert!(button(long).show(ui).rect.width() > 64.0);
                let short = button("4:1").show(ui).rect.width();
                assert_eq!(button("4:1").max_width(200.0).show(ui).rect.width(), short);

                let font = super::medium(12.0);
                let cut = super::layout_within(ui, long, font.clone(), super::text(), 40.0);
                assert!(cut.elided && cut.size().x <= 40.0 && cut.rows.len() == 1);
                let last = cut.rows[0].glyphs.last().map(|glyph| glyph.chr);
                assert_eq!(last, Some('\u{2026}'));
                let whole = super::layout_within(ui, "4:1", font, super::text(), 40.0);
                assert!(!whole.elided);
                assert_eq!(whole.rows[0].glyphs.len(), 3);
                checked = true;
            });
        harness.run_steps(2);
        drop(harness);
        assert!(checked, "the second pass never ran");
    }

    #[test]
    fn shift_drag_is_ten_times_finer_than_an_ordinary_knob_drag() {
        let ordinary = knob_drag_delta(-20.0, 100.0, false);
        let fine = knob_drag_delta(-20.0, 100.0, true);
        assert_eq!(ordinary, 10.0);
        assert_eq!(fine, 1.0);
    }
}
