//! The library's table, and the only one in the app.
//!
//! Tones from the library and from TonePush's catalog are drawn by this: they
//! differ in their columns and in nothing else, which is the point. They are
//! one library with two views of itself, and two tables that behaved
//! differently would say otherwise.
//!
//! fastframe-ui's [`Table`](fastframe_ui::Table) draws it, through
//! TonePush's own table style: rows are virtualised, so a library of a few
//! thousand tones lays out only the twenty you can see, and the first columns
//! are fixed, so scrolling sideways never takes the name away from the row it
//! belongs to. The selection, the sort and the cell being typed into stay
//! TonePush's: the table reports clicks and leaves the keys to the app.
//!
//! The cells are prepared as plain values before the table draws. Reading them
//! costs a few short strings per row and it buys the whole thing being a value:
//! sorting, selection and editing all happen on data rather than inside a
//! drawing closure, where borrowing the app twice is a fight.
//!
//! It is drawn as the 2026-10-01 redesign draws a table: 34-point rows with a
//! hairline between them and no stripes, a 32-point header of captions, the
//! selection a neutral fill, and the sorted column named in the ink of the
//! rows rather than in amber, which is kept for the next action.

use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use crate::shell;
use crate::theme::{self, Icon};

/// How far a cell's contents sit from its column's left edge.
const PADDING: f32 = 8.0;

/// How tall the header is.
pub const HEADER_HEIGHT: f32 = 32.0;

/// What a cell holds.
pub enum Cell {
    /// Ordinary text.
    Text(String),
    /// Text in the second voice: derived, not typed, and not editable.
    Dim(String),
    /// Text that asks for attention, in the hot voice: "v2 · library has v3".
    Hot(String),
    /// A group's caption across its row, spaced capitals: "SETLISTS 2".
    Group(String),
    /// Words after a small icon: who can see a tone, "Everyone".
    Seen { icon: theme::Icon, text: String },
    /// A tone's name, in the row's strongest weight, with a quieter tag after
    /// it for a tone from another pedal family ("PRO").
    Name { text: String, tag: Option<String> },
    /// Two things in one column, the second quieter: "Static Bloom · June
    /// Arcade". Sorts on the first.
    Pair { text: String, aside: String },
    /// Read-only text whose sort key is not its presentation (for example a
    /// comma-formatted download count or a shortened ISO timestamp).
    Value {
        text: String,
        key: String,
        dim: bool,
    },
    /// A chain as a strip of category colours; sorts on `key`.
    Chain {
        chain: Vec<shell::Mini>,
        key: String,
    },
    /// A rating out of five as stars. Clicking a star rates, when `editable`.
    Stars { rating: u8, editable: bool },
    /// Where a tone is: one icon per place, each its own button. The last
    /// value says whether this particular view offers an action there. Sync
    /// can still be unknown while sending is useful (for example before the
    /// first pedal backup has finished), so actionability cannot be inferred
    /// from the sync state alone. The words are the place's hover.
    Places(Vec<(theme::Icon, theme::Sync, String, bool)>),
    /// Which pedal a tone is for (docs/design/library-workflow-2026-10-02,
    /// 16): the family, then the model unless the column keeps only the
    /// family, dashed when the pedal connected cannot play it, with the
    /// whole of it and the reason on hover. Empty when nothing is known.
    Marker {
        family: &'static str,
        model: String,
        solid: bool,
        compact: bool,
        hover: String,
    },
}

impl Cell {
    /// What this cell sorts on. A dot sorts by its state, so clicking that
    /// header gathers everything that needs doing.
    fn key(&self) -> SortKey {
        match self {
            Cell::Text(t) | Cell::Dim(t) | Cell::Hot(t) | Cell::Group(t) => {
                SortKey::Text(t.to_lowercase())
            }
            Cell::Seen { text, .. } => SortKey::Text(text.to_lowercase()),
            Cell::Name { text, .. } | Cell::Pair { text, .. } => SortKey::Text(text.to_lowercase()),
            Cell::Value { key, .. } | Cell::Chain { key, .. } => SortKey::Text(key.clone()),
            Cell::Stars { rating, .. } => SortKey::Text(rating.to_string()),
            Cell::Marker { family, model, .. } => SortKey::Text(format!("{family} {model}")),
            // Sorted so everything with something to do gathers at the top.
            Cell::Places(places) => SortKey::Text(
                places
                    .iter()
                    .map(|(_, state, _, _)| match state {
                        theme::Sync::Working | theme::Sync::Live => '0',
                        theme::Sync::Differs => '1',
                        theme::Sync::Absent => '2',
                        theme::Sync::Same => '3',
                        theme::Sync::Unknown => '4',
                    })
                    .collect(),
            ),
        }
    }
}

/// What a cell sorts on: its words, or its state written as a rank.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum SortKey {
    Text(String),
}

/// A column: what it is called, how wide, and whether its cells can be typed
/// into.
pub struct Column {
    /// Owned rather than static: a header can depend on what is in the column.
    pub title: String,
    pub width: f32,
    pub editable: bool,
    /// Fills whatever is left. At most one column should say yes.
    pub fills: bool,
}

impl Column {
    pub fn new(title: impl Into<String>, width: f32) -> Column {
        Column {
            title: title.into(),
            width,
            editable: false,
            fills: false,
        }
    }

    pub fn editable(mut self) -> Column {
        self.editable = true;
        self
    }

    pub fn fills(mut self) -> Column {
        self.fills = true;
        self
    }
}

/// Everything the table needs to draw, prepared.
#[derive(Default)]
pub struct Grid {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Cell>>,
    /// Which rows are picked out, by row index into `rows`.
    pub chosen: Vec<bool>,
    /// The one row whose details the inspector is showing.
    pub selected: Option<usize>,
    /// Which column orders the rows, and which way. Only used for the arrow;
    /// the caller has already sorted.
    pub sort: (usize, bool),
    /// How many columns stay put when the table is scrolled sideways.
    pub sticky: usize,
    /// The cell being typed into, and what has been typed so far.
    pub editing: Option<(usize, usize)>,
    pub draft: String,
    /// Optional columns offered by right-clicking any column header. The
    /// caller-provided key is returned unchanged when visibility is toggled.
    pub column_choices: Vec<(usize, String, bool)>,
    /// Said before the optional cue icon when there are no rows. The headers
    /// still show, because an empty table should still say what it would hold.
    pub nothing_yet: &'static str,
    /// The exact interface glyph an empty-state instruction refers to.
    pub nothing_icon: Option<theme::Icon>,
    /// The rest of the sentence after [`Self::nothing_icon`], allowing the
    /// actual glyph to sit where its name would otherwise have to be.
    pub nothing_after_icon: &'static str,
    /// How tall the header is. Zero means [`HEADER_HEIGHT`].
    pub header_height: f32,
    /// Scroll this row into view, by its place among the rows drawn: a row
    /// chosen from elsewhere (the loaded preset's tone) is brought to where
    /// it can be seen.
    pub reveal: Option<usize>,
    /// Scroll no further than brings the revealed row into view, as a step
    /// with the arrow keys does, rather than to near the top.
    pub reveal_near: bool,
    /// The row playing on the pedal, tinted and outlined in amber, and
    /// whether it is still on its way.
    pub playing: Option<(usize, bool)>,
    /// Rows can be dragged out of the table.
    pub draggable: bool,
    /// A click on a row plays it. A click on the selected row then types
    /// into it only while that row is the one playing: a selected row that
    /// is not playing plays again.
    pub click_plays: bool,
}

impl Grid {
    /// Put the rows in their displayed order and return where each one came
    /// from. Selection and editing follow their rows automatically.
    ///
    /// A cell may have to build a lowercase or formatted key. Caching those
    /// keys means one allocation per row instead of one per sort comparison,
    /// which matters when the library holds thousands of tones.
    pub fn sort_rows(&mut self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        let Some(columns) = self.rows.first().map(Vec::len).filter(|&len| len > 0) else {
            return order;
        };
        let sorting = self.sort.0.min(columns - 1);
        order.sort_by_cached_key(|&row| self.rows[row][sorting].key());
        if !self.sort.1 {
            order.reverse();
        }

        self.rows = reorder(std::mem::take(&mut self.rows), &order);
        if self.chosen.len() == order.len() {
            self.chosen = order.iter().map(|&row| self.chosen[row]).collect();
        }
        self.selected = self
            .selected
            .and_then(|selected| order.iter().position(|&row| row == selected));
        self.playing = self.playing.and_then(|(playing, loading)| {
            order
                .iter()
                .position(|&row| row == playing)
                .map(|row| (row, loading))
        });
        self.editing = self.editing.and_then(|(editing, column)| {
            order
                .iter()
                .position(|&row| row == editing)
                .map(|row| (row, column))
        });
        order
    }
}

/// Put values back in an order worked out without cloning them.
fn reorder<T>(values: Vec<T>, order: &[usize]) -> Vec<T> {
    let mut held: Vec<Option<T>> = values.into_iter().map(Some).collect();
    order
        .iter()
        .filter_map(|&index| held.get_mut(index).and_then(Option::take))
        .collect()
}

/// What a person did to the table this frame.
#[derive(Default)]
pub struct Did {
    pub clicked: Option<(usize, bool, bool)>,
    pub double_clicked: Option<usize>,
    /// Which row's place icon was pressed, and which of them.
    pub place: Option<(usize, usize)>,
    /// A row rated with its stars, and the rating: clicking the rating a row
    /// already has takes it away.
    pub rated: Option<(usize, u8)>,
    /// Start typing in this cell.
    pub edit: Option<(usize, usize)>,
    /// Finish typing: keep it, or throw it away.
    pub committed: bool,
    pub cancelled: bool,
    pub sort: Option<usize>,
    /// A header context-menu choice: caller key and new visibility.
    pub column_visibility: Option<(usize, bool)>,
    /// A right-click on a row: its menu is the caller's to draw.
    pub context: Option<usize>,
    /// Where the selected row's first cell was drawn this frame, for a menu
    /// opened from the keyboard.
    pub selected_rect: Option<Rect>,
    /// Furthest row the virtual table actually painted this frame. Callers
    /// with paged backing data use this to prefetch shortly before the reader
    /// reaches the rows they have not loaded yet.
    pub last_visible: Option<usize>,
    /// A row started being dragged out of the table.
    pub drag_started: Option<usize>,
}

/// Draw it, and answer with what happened.
pub fn show(ui: &mut Ui, id: &str, grid: &mut Grid) -> Did {
    show_filling(ui, id, grid, None)
}

/// Makes a row's cells, by its place among the rows drawn.
pub type Fill<'a> = &'a mut dyn FnMut(usize) -> Vec<Cell>;

/// [`show`] for a grid whose rows are left empty until they are drawn:
/// `fill` makes a row's cells the first time the table draws it, so a
/// library of thousands builds only the rows on screen. The rows must
/// already be in their order, which the caller works out from
/// [`sort_order`].
pub fn show_lazily(ui: &mut Ui, id: &str, grid: &mut Grid, fill: Fill<'_>) -> Did {
    show_filling(ui, id, grid, Some(fill))
}

/// The order that sorts rows on these cells, one per row: ascending, or
/// that turned around. The same order [`Grid::sort_rows`] puts rows in.
pub fn sort_order(cells: &[Cell], ascending: bool) -> Vec<usize> {
    let mut order: Vec<usize> = (0..cells.len()).collect();
    order.sort_by_cached_key(|&row| cells[row].key());
    if !ascending {
        order.reverse();
    }
    order
}

fn show_filling<'a>(ui: &mut Ui, id: &str, grid: &'a mut Grid, fill: Option<Fill<'a>>) -> Did {
    if grid.rows.is_empty() && !grid.nothing_yet.is_empty() {
        // Headers first, then the sentence under them: an empty table that
        // shows nothing at all looks broken, and one that shows only a sentence
        // does not say what it is for.
        let column_visibility = draw_headers(ui, grid);
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(PADDING + 8.0);
            theme::label(
                ui,
                grid.nothing_yet,
                theme::regular(theme::BODY),
                theme::muted(),
            );
            if let Some(icon) = grid.nothing_icon {
                theme::place_enabled(ui, icon, theme::Sync::Absent, false);
                if !grid.nothing_after_icon.is_empty() {
                    theme::label(
                        ui,
                        grid.nothing_after_icon,
                        theme::regular(theme::BODY),
                        theme::muted(),
                    );
                }
            }
        });
        return Did {
            column_visibility,
            ..Default::default()
        };
    }

    let available = ui.available_width();
    let left = ui.cursor().left();
    let headers = header_height(grid);
    let rows_height = grid.rows.len() as f32 * row_height(ui);
    // The rows overflow when they and the header are taller than the room:
    // fastframe-ui then keeps the scrollbar's track clear of the columns.
    let overflows = headers + rows_height > ui.available_height() + 0.5;
    // Every column is widened by its own padding below, so the filling column
    // has to give that room back for every one of them - including its own.
    // Counting only the fixed widths made the columns add up to wider than the
    // table and put a scrollbar under a table that fitted.
    let fixed: f32 = grid
        .columns
        .iter()
        .filter(|c| !c.fills)
        .map(|c| c.width)
        .sum::<f32>()
        + PADDING * grid.columns.len() as f32;
    // The margin is for the scrollbar down the right, as far as the egui
    // scrollbar the table used to have stood in: the table keeps the same
    // room clear while the rows overflow.
    let margin = SCROLLBAR_GAP;
    let columns: Vec<fastframe_ui::Column<'static>> = grid
        .columns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            // The width asked for is a floor, not a suggestion: a column
            // that could be dragged narrower than its default would cut
            // its header short, and nobody has ever wanted that.
            let width = fill_width(c, available, fixed, margin);
            let column = fastframe_ui::Column::new(i.to_string(), c.title.clone())
                .width(width)
                .min_width(width)
                .max_width(drag_ceiling(width))
                .resizable(!c.fills)
                .sortable();
            if i < grid.sticky {
                column.fixed()
            } else {
                column
            }
        })
        .collect();
    // What the table keeps between frames: the widths dragged and the
    // order. The sort and the selection stay the caller's.
    let state_id = ui.make_persistent_id(("tonepush-table", id));
    let mut state: fastframe_ui::TableState = ui
        .data_mut(|data| data.get_temp(state_id))
        .unwrap_or_default();
    // Where the columns end, as dragged: the rows' fills and lines stop
    // there, as they always have.
    let columns_right = left
        + columns
            .iter()
            .zip(&grid.columns)
            .map(|(column, c)| {
                let width = fill_width(c, available, fixed, margin);
                if c.fills {
                    width
                } else {
                    state
                        .widths
                        .get(column.key())
                        .map_or(width, |dragged| dragged.clamp(width, drag_ceiling(width)))
                }
            })
            .sum::<f32>();
    let (sorting, ascending) = grid.sort;
    state.sort = Some(fastframe_ui::TableSort {
        column: sorting.to_string(),
        sort: if ascending {
            fastframe_ui::ColumnSort::Ascending
        } else {
            fastframe_ui::ColumnSort::Descending
        },
    });

    let style = PushTable {
        right: columns_right,
        table_right: left + available,
        rows_height,
        overflows,
    };
    let reveal = grid.reveal;
    let near = grid.reveal_near;
    let draggable = grid.draggable;
    let mut delegate = Delegate {
        grid,
        fill,
        did: Did::default(),
        id: ui.scope_id().with(id),
    };
    let mut table = fastframe_ui::Table::new(&mut state, &columns)
        .id_salt(id)
        .style(&style)
        .bordered(false)
        .fixed_cols_border(false)
        .multi_select(true)
        .app_selection(true)
        .scrollbar_mode(fastframe_ui::ScrollbarMode::Always)
        .scrollbar_gap(SCROLLBAR_GAP)
        // As far short of the scrollbars as egui's floating bars kept the
        // content they scrolled.
        .scrollbar_inset(ui.spacing().scroll.allocated_width())
        .sort_cycle(fastframe_ui::SortCycle::AscendingDescending)
        .drag_rows(draggable)
        .header_height(headers)
        .max_height(ui.available_height());
    // Two rows above it, so it reads in its place in the list; or, after a
    // step with the arrow keys, no further than brings it into view.
    if let Some(row) = reveal {
        table = if near {
            table.scroll_to_row(row, None)
        } else {
            table.scroll_to_rows(row.saturating_sub(2)..=row, Some(egui::Align::Min))
        };
    }
    let shown = table.show(ui, &mut delegate);
    let Delegate { grid, mut did, .. } = delegate;

    if shown.sort_changed {
        // A click on the column already sorting turns it around, which the
        // caller does: the table only says which column was clicked.
        did.sort = shown.header_clicked;
    }
    if let Some((row, pick)) = shown.picked {
        let (ctrl, shift) = match pick {
            fastframe_ui::Pick::Toggle => (true, false),
            fastframe_ui::Pick::Range => (false, true),
            _ => (false, false),
        };
        // A click on a row that is already selected, in a column that can
        // be typed into, starts typing: the same gesture every file
        // manager uses to rename. Nothing is lost, because the click could
        // not have changed the selection anyway.
        let col = shown.clicked_column;
        let editable = col
            .and_then(|col| grid.columns.get(col))
            .is_some_and(|c| c.editable);
        let playing = grid.playing.is_some_and(|(playing, _)| playing == row);
        let quiet = !grid.click_plays || playing;
        if editable && quiet && grid.selected == Some(row) && !ctrl && !shift {
            did.edit = col.map(|col| (row, col));
        } else {
            did.clicked = Some((row, ctrl, shift));
        }
    }
    if let Some(row) = shown.activated {
        did.double_clicked = Some(row);
    }
    if let Some(row) = shown.secondary_clicked {
        did.context = Some(row);
    }

    // The column chooser: a menu at the pointer, on a right-click on any
    // header.
    if !grid.column_choices.is_empty() {
        let chooser = ui.scope_id().with((id, "columns"));
        if shown.header_secondary_clicked.is_some() {
            if let Some(at) = ui.input(|input| input.pointer.interact_pos()) {
                fastframe_ui::Menu::open_at(ui.ctx(), chooser, at);
            }
        }
        let choices = &grid.column_choices;
        if let Some(Some(choice)) = theme::menu(200.0)
            .id(chooser)
            .show_context(&shown.response, |menu| column_menu(menu, choices))
        {
            did.column_visibility = Some(choice);
        }
    }

    state.sort = None;
    ui.data_mut(|data| data.insert_temp(state_id, state));
    did
}

/// How much room the columns leave the scrollbar down the right, as the
/// egui scrollbar they used to stand in did.
const SCROLLBAR_GAP: f32 = 12.0;
/// The gap fastframe keeps at each end of a scrollbar's thumb.
const THUMB_INSET: f32 = 4.0;

/// How wide a column may be dragged, given the width it starts at.
///
/// 800 is the sensible stopping point for dragging a column of text wider, and
/// it used to be written as a flat maximum. But a column that fills takes
/// whatever the window leaves it, and on a wide enough window that is more than
/// 800 - which made the range `1007.75..=800.0`, and egui clamps into that
/// range, and a clamp whose min exceeds its max panics. Opening a setlist on a
/// large display was enough to do it.
///
/// A ceiling below the floor is not a ceiling. The width a column already needs
/// is the least it may be allowed.
fn drag_ceiling(width: f32) -> f32 {
    width.max(800.0)
}

/// A column's width, padding included: its own, or for the one that fills,
/// what the others and the scrollbar's margin leave.
fn fill_width(column: &Column, available: f32, fixed: f32, margin: f32) -> f32 {
    let width = if column.fills {
        (available - fixed - margin).max(90.0)
    } else {
        column.width
    };
    width + PADDING
}

/// How tall a row is: the look's, which is the library pane's.
fn row_height(ui: &Ui) -> f32 {
    fastframe_ui::tokens(ui.ctx())
        .shape
        .metrics
        .table
        .row_heights[fastframe_ui::Size::Medium]
}

/// How tall this table's header is.
fn header_height(grid: &Grid) -> f32 {
    if grid.header_height > 0.0 {
        grid.header_height
    } else {
        HEADER_HEIGHT
    }
}

/// A header's title, with the sort arrow after it when it orders the rows.
fn paint_header(ui: &Ui, rect: Rect, title: &str, sorting: Option<bool>, hovered: bool) {
    if hovered {
        paint_header_wash(ui.painter(), rect);
    }
    if title.is_empty() {
        return;
    }
    let galley = shell::galley(
        ui,
        title,
        theme::semibold(12.0),
        if sorting.is_some() {
            theme::text_soft()
        } else {
            theme::muted()
        },
    );
    let width = galley.size().x;
    let x = rect.left() + PADDING;
    shell::paint_line(ui, galley, x, rect.center().y);
    if let Some(ascending) = sorting {
        theme::paint_icon(
            ui,
            if ascending {
                Icon::ChevronUp
            } else {
                Icon::ChevronDown
            },
            Pos2::new(x + width + 9.0, rect.center().y),
            12.0,
            theme::text_soft(),
        );
    }
}

/// The wash under a header the pointer is on.
fn paint_header_wash(painter: &egui::Painter, rect: Rect) {
    painter.rect_filled(
        rect.shrink2(Vec2::new(2.0, 4.0)),
        CornerRadius::same(6),
        theme::alpha(theme::hover(), 0.6),
    );
}

/// The header row on its own, for when there are no rows to hang it above.
fn draw_headers(ui: &mut Ui, grid: &Grid) -> Option<(usize, bool)> {
    let mut changed = None;
    let top = ui.cursor().top();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, column) in grid.columns.iter().enumerate() {
            let width = if column.fills {
                ui.available_width()
            } else {
                column.width + PADDING
            };
            let (rect, hit) =
                ui.allocate_exact_size(Vec2::new(width, header_height(grid)), Sense::click());
            if ui.is_rect_visible(rect) {
                paint_header(
                    ui,
                    rect,
                    &column.title,
                    (i == grid.sort.0).then_some(grid.sort.1),
                    false,
                );
            }
            if let Some(choice) = column_context_menu(&hit, &grid.column_choices) {
                changed = Some(choice);
            }
        }
    });
    let full = ui.max_rect();
    ui.painter().hline(
        full.x_range(),
        top + header_height(grid) - 0.5,
        Stroke::new(1.0, theme::line()),
    );
    changed
}

/// The same visibility menu belongs to every header cell. Keeping it here
/// also gives an empty table (whose headers are drawn without a table) the
/// identical interaction.
fn column_context_menu(
    response: &egui::Response,
    choices: &[(usize, String, bool)],
) -> Option<(usize, bool)> {
    if choices.is_empty() {
        return None;
    }
    let mut changed = None;
    crate::theme::menu(200.0).show_context(response, |ui| {
        if let Some(choice) = column_menu(ui, choices) {
            changed = Some(choice);
        }
    });
    changed
}

/// Which columns to show, as a menu of checked rows. Shared with any button
/// that offers the same choice.
pub fn column_menu(
    ui: &mut fastframe_ui::MenuUi<'_>,
    choices: &[(usize, String, bool)],
) -> Option<(usize, bool)> {
    theme::menu_header(ui, "Columns", None);
    let mut changed = None;
    for (key, title, shown) in choices {
        if theme::menu_item(ui, shown.then_some(Icon::Check), title, None).clicked() {
            changed = Some((*key, !*shown));
        }
    }
    changed
}

/// How TonePush draws a table, as the 2026-10-01 redesign does: a hairline
/// under every row and none between columns, the selection a neutral fill,
/// the row under the pointer a lighter one, the row playing on the pedal
/// amber and outlined, and egui's thin scrollbar.
struct PushTable {
    /// Where the columns end: the rows' fills and lines stop there, as
    /// they always have, short of the scrollbar's margin.
    right: f32,
    /// Where the table ends: the header's line is drawn when the table
    /// asks for it across the whole header.
    table_right: f32,
    /// How tall the rows are together, for the scrollbar's handle.
    rows_height: f32,
    /// Whether the rows overflow, so the scrollbar shows.
    overflows: bool,
}

impl fastframe_ui::TableStyle for PushTable {
    /// egui's fades at the edges the rows scroll past, in the panel's
    /// colour, as egui's scroll areas drew them: the look's table
    /// background, which fastframe-ui fades into, is left clear.
    fn paint_viewport(&self, viewport: &fastframe_ui::TableViewport<'_>) {
        let style = viewport.painter().ctx().global_style();
        viewport.paint_fades(style.visuals.panel_fill);
    }

    fn paint_row(&self, row: &fastframe_ui::TableRowConfiguration<'_>) {
        // The whole row is painted once, before its cells; under a fixed
        // column it has already been, and nothing scrolls under one that
        // the table does not clip away.
        if row.fixed {
            return;
        }
        let rect = Rect::from_x_y_ranges(
            row.rect.left()..=self.right.min(row.rect.right()),
            row.rect.y_range(),
        );
        let painter = row.painter();
        // Selection is a neutral fill: amber is kept for the next action,
        // and for the row playing on the pedal.
        let background = if row.state.current {
            Some(theme::accent_soft())
        } else if row.state.selected {
            Some(theme::hover())
        } else if row.state.hovered {
            Some(theme::alpha(theme::hover(), 0.45))
        } else {
            None
        };
        if let Some(fill) = background {
            painter.rect_filled(rect, CornerRadius::ZERO, fill);
        }
        painter.hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, theme::line_soft()),
        );
        if row.state.current {
            // The outline's ends are drawn by the first and last cells, so
            // they sit where the columns do.
            let stroke = Stroke::new(1.0, theme::accent_line());
            painter.hline(rect.x_range(), rect.top() + 0.5, stroke);
            painter.hline(rect.x_range(), rect.bottom() - 0.5, stroke);
        }
    }

    fn paint_header(&self, header: &fastframe_ui::TableHeaderConfiguration<'_>) {
        // The whole cell sorts, not just the few pixels the word covers, and
        // the wash says so. The title and its arrow are the delegate's.
        if header.state.hovered {
            paint_header_wash(header.painter(), header.rect);
        }
    }

    fn paint_header_divider(
        &self,
        painter: &egui::Painter,
        _theme: &fastframe_ui::Tokens,
        rect: Rect,
    ) {
        // Once, under the whole header; the table asks again under each
        // fixed header cell, which stops short of the table's edge.
        if rect.right() < self.table_right - 0.5 {
            return;
        }
        painter.hline(
            rect.left()..=self.right.min(rect.right()),
            rect.bottom() - 0.5,
            Stroke::new(1.0, theme::line()),
        );
    }

    fn paint_resize_handle(
        &self,
        painter: &egui::Painter,
        _theme: &fastframe_ui::Tokens,
        rect: Rect,
        state: fastframe_ui::ControlState,
    ) {
        // The lines between columns show only where a column is being
        // resized: the design's table has none at rest.
        if state.hovered || state.pressed {
            let x = rect.right().round() - 0.5;
            painter.vline(x, rect.y_range(), Stroke::new(1.0, theme::line()));
        }
    }

    fn paint_scrollbar(&self, bar: &fastframe_ui::TableScrollbar<'_>) {
        // egui's thin floating bar, as the table's scroll area drew it: a
        // track the floating width wide along the table's edge, the full bar
        // width under the pointer, and the handle as long as the view is of
        // the rows.
        // How much of the content the view shows, from fastframe's thumb:
        // as long, with its insets, as that share of the track.
        let inset = 2.0 * THUMB_INSET;
        let shown = if bar.vertical {
            (bar.thumb.height() + inset) / bar.track.height()
        } else {
            (bar.thumb.width() + inset) / bar.track.width()
        };
        // egui showed each bar only while its axis overflowed.
        if (bar.vertical && !self.overflows) || (!bar.vertical && shown >= 0.999) {
            return;
        }
        let ctx = bar.painter().ctx().clone();
        let scroll = ctx.global_style().spacing.scroll;
        let visuals = ctx.global_style().visuals.clone();
        let wide = bar.state.hovered || bar.state.pressed;
        let width = if wide {
            scroll.bar_width
        } else {
            scroll.floating_width
        };
        let (track, along, content) = if bar.vertical {
            let right = bar.track.right() - scroll.bar_outer_margin;
            (
                Rect::from_x_y_ranges(right - width..=right, bar.track.y_range()),
                bar.track.y_range(),
                self.rows_height,
            )
        } else {
            let bottom = bar.track.bottom() - scroll.bar_outer_margin;
            (
                Rect::from_x_y_ranges(bar.track.x_range(), bottom - width..=bottom),
                bar.track.x_range(),
                bar.track.width() / shown.max(f32::EPSILON),
            )
        };
        let length = along.span();
        // How far along the thumb the table placed is, from 0 to 1.
        let (start, thumb) = if bar.vertical {
            (bar.thumb.top() - bar.track.top(), bar.thumb.height())
        } else {
            (bar.thumb.left() - bar.track.left(), bar.thumb.width())
        };
        // fastframe's thumb keeps its inset at each end of its travel.
        let travel = (length - thumb - inset).max(0.0);
        let t = if travel > 0.0 {
            (start - THUMB_INSET) / travel
        } else {
            0.0
        };
        let handle = (length * length / content.max(length)).max(scroll.handle_min_length);
        let from = along.min + t.clamp(0.0, 1.0) * (length - handle);
        let handle = if bar.vertical {
            Rect::from_x_y_ranges(track.x_range(), from..=from + handle)
        } else {
            Rect::from_x_y_ranges(from..=from + handle, track.y_range())
        };
        let (widget, opacity) = if bar.state.pressed {
            (&visuals.widgets.active, scroll.interact_handle_opacity)
        } else if bar.state.hovered {
            (&visuals.widgets.hovered, scroll.interact_handle_opacity)
        } else {
            (&visuals.widgets.inactive, scroll.dormant_handle_opacity)
        };
        let background = if wide {
            scroll.interact_background_opacity
        } else {
            scroll.dormant_background_opacity
        };
        let colour = if scroll.foreground_color {
            widget.fg_stroke.color
        } else {
            widget.bg_fill
        };
        let painter = bar.painter();
        painter.add(egui::Shape::rect_filled(
            track,
            widget.corner_radius,
            visuals
                .extreme_bg_color
                .gamma_multiply(background * bar.opacity),
        ));
        painter.add(egui::Shape::rect_filled(
            handle,
            widget.corner_radius,
            colour.gamma_multiply(opacity * bar.opacity),
        ));
    }
}

struct Delegate<'a> {
    grid: &'a mut Grid,
    /// Makes the cells of a row left empty, when it is drawn.
    fill: Option<Fill<'a>>,
    did: Did,
    /// The table's own id, for anything inside a cell that has to be the *same*
    /// widget from one frame to the next: keyboard focus is held by id, and
    /// a field left to name itself can come out with a different id and
    /// lose the focus it just asked for.
    id: egui::Id,
}

/// Five stars at `x`, filled to `rating`; returns the star under the pointer.
fn paint_stars(ui: &Ui, centre_y: f32, x: f32, rating: u8, pointer: Option<Pos2>) -> Option<u8> {
    let mut under = None;
    for star in 1..=5u8 {
        let centre = Pos2::new(x + 6.0 + f32::from(star - 1) * 14.0, centre_y);
        let hit = Rect::from_center_size(centre, Vec2::new(14.0, 18.0));
        if pointer.is_some_and(|p| hit.contains(p)) {
            under = Some(star);
        }
    }
    let shown = under.unwrap_or(rating);
    for star in 1..=5u8 {
        let centre = Pos2::new(x + 6.0 + f32::from(star - 1) * 14.0, centre_y);
        let filled = star <= shown;
        theme::paint_icon(
            ui,
            if filled { Icon::StarOn } else { Icon::Star },
            centre,
            12.0,
            if filled {
                theme::accent()
            } else {
                theme::faint()
            },
        );
    }
    under
}

impl Delegate<'_> {
    /// Makes the cells of `row` if they were left empty.
    fn filled(&mut self, row: usize) {
        if let (Some(fill), Some(cells)) = (self.fill.as_mut(), self.grid.rows.get_mut(row)) {
            if cells.is_empty() {
                *cells = fill(row);
            }
        }
    }
}

impl fastframe_ui::TableDelegate for Delegate<'_> {
    fn row_count(&self) -> usize {
        self.grid.rows.len()
    }

    fn is_current(&self, row: usize) -> bool {
        self.grid.playing.is_some_and(|(playing, _)| playing == row)
    }

    fn is_selected(&self, row: usize) -> bool {
        self.grid.chosen.get(row).copied().unwrap_or(false) || self.grid.selected == Some(row)
    }

    fn row_response(&mut self, row: usize, response: &egui::Response) {
        if response.drag_started() {
            self.did.drag_started = Some(row);
        }
    }

    /// Rows are dragged out of the table by TonePush's own drag: the caller
    /// starts it, with its own payload, from the row the drag began on.
    fn row_drag_payload(&mut self, _ctx: &egui::Context, _rows: &fastframe_ui::TableRows) -> bool {
        true
    }

    /// TonePush's drag draws its own ghost at the pointer.
    fn row_drag_ghost(&mut self, _ui: &mut Ui, _rows: &fastframe_ui::TableRows) -> bool {
        true
    }

    /// Makes the rows about to show, and says how far down they reach:
    /// the cloud's next page is asked for near the last of them. A row's
    /// cells are made once, so there is nothing to gain from making them
    /// a screen early.
    fn prefetch(&mut self, rows: &fastframe_ui::TablePrefetch) {
        let rows = rows.visible.clone();
        for row in rows.clone() {
            self.filled(row);
        }
        if let Some(last) = rows.last() {
            self.did.last_visible = Some(last);
        }
    }

    fn header(&mut self, ui: &mut Ui, column: usize, _key: &str) -> bool {
        let Some(spec) = self.grid.columns.get(column) else {
            return true;
        };
        // The title and its arrow, from the cell's left edge rather than
        // the room the table leaves of it: the arrow follows the word.
        let rect = Rect::from_x_y_ranges(
            ui.max_rect().left()..=ui.clip_rect().right(),
            ui.clip_rect().y_range(),
        );
        let (sorting, ascending) = self.grid.sort;
        if ui.is_rect_visible(rect) {
            paint_header(
                ui,
                rect,
                &spec.title,
                (column == sorting).then_some(ascending),
                false,
            );
        }
        let hover = if self.grid.column_choices.is_empty() {
            "Sort by this column"
        } else {
            "Sort by this column. Right-click to choose columns"
        };
        ui.interact(rect, self.id.with(("header", column)), Sense::hover())
            .on_hover_text(hover);
        true
    }

    fn row_overlay(&mut self, overlay: &fastframe_ui::TableRowOverlay<'_>) {
        let (painter, rect) = (overlay.painter(), overlay.rect);
        // A caption is not clipped to its column: it reads across the row,
        // as the group's heading.
        let Some(Cell::Group(text)) = self
            .grid
            .rows
            .get(overlay.row)
            .and_then(|cells| cells.first())
        else {
            return;
        };
        let galley = painter.layout_job(theme::paint::spaced(
            &text.to_uppercase(),
            theme::semibold(theme::CAPTION),
            theme::muted(),
            0.07,
        ));
        let painter = painter.with_clip_rect(
            painter
                .clip_rect()
                .intersect(rect.with_max_x(rect.left() + 320.0)),
        );
        let height = galley.size().y;
        painter.galley(
            Pos2::new(rect.left() + PADDING + 8.0, rect.center().y - height / 2.0),
            galley,
            Color32::PLACEHOLDER,
        );
    }

    fn cell(&mut self, ui: &mut Ui, cell: &fastframe_ui::TableCell<'_>) {
        let row = cell.row;
        let col = cell.column;
        let rect = ui.max_rect();
        let clip = ui.clip_rect();
        let visible = !ui.is_sizing_pass() && clip.intersect(rect).is_positive();
        if visible && col == 0 && self.grid.selected == Some(row) {
            self.did.selected_rect = Some(rect);
        }
        if self.grid.playing.is_some_and(|(playing, _)| playing == row) {
            // The row's outline, its ends where the first and last columns
            // are.
            let stroke = Stroke::new(1.0, theme::accent_line());
            if col == 0 {
                ui.painter()
                    .vline(rect.left() + 0.5, rect.y_range(), stroke);
            }
            if col + 1 == self.grid.columns.len() {
                ui.painter()
                    .vline(rect.right() - 0.5, rect.y_range(), stroke);
            }
        }

        let editing = self.grid.editing == Some((row, col));
        if editing {
            if !visible {
                return;
            }
            // No cell-wide target while a cell is a field: the field is the
            // cell, and a second widget over it takes the keyboard focus it
            // is asking for.
            ui.add_space(PADDING);
            let mut shown = egui::TextEdit::singleline(&mut self.grid.draft)
                .id(self.id.with(("editing", row, col)))
                .desired_width(f32::INFINITY)
                .font(theme::regular(theme::BODY))
                .frame(egui::Frame::NONE)
                .show(ui);
            let field = shown.response;
            if !field.has_focus() && !field.lost_focus() {
                field.request_focus();
                // With everything selected, so the first thing typed replaces
                // what was there. A cell opens on the value it already holds,
                // and typing 35 into one reading "0 %" left "0 %35" - which is
                // not what anybody meant and is not what a rename does anywhere
                // else either.
                let all = egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(self.grid.draft.chars().count()),
                );
                shown.state.cursor.set_char_range(Some(all));
                shown.state.store(ui.ctx(), field.id);
            }
            ui.painter().hline(
                (rect.left() + PADDING)..=(rect.right() - 4.0),
                rect.bottom() - 6.0,
                Stroke::new(1.0, theme::accent_line()),
            );
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.did.cancelled = true;
            } else if field.lost_focus() {
                self.did.committed = true;
            }
            return;
        }

        self.filled(row);
        let Some(content) = self.grid.rows.get(row).and_then(|r| r.get(col)) else {
            return;
        };
        let left = rect.left() + PADDING;
        let room = (rect.right() - left - 6.0).max(8.0);
        let y = rect.center().y;
        match content {
            Cell::Places(places) => {
                let places = places.clone();
                // On the row's centre line, like the text beside them.
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(Rect::from_min_max(
                            Pos2::new(left, rect.top()),
                            rect.right_bottom(),
                        ))
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                child.spacing_mut().item_spacing.x = 4.0;
                for (n, (icon, state, hover, enabled)) in places.iter().enumerate() {
                    let hit = theme::place_enabled(&mut child, *icon, *state, *enabled);
                    let hit = if hover.is_empty() {
                        hit
                    } else {
                        hit.on_hover_text(hover.as_str())
                    };
                    // A click the place took is not a click on the row as
                    // well: pressing Push sends a tone, and does not also
                    // pick the row.
                    if *enabled && hit.clicked() {
                        self.did.place = Some((row, n));
                    }
                }
            }
            Cell::Text(text) => {
                let galley = shell::elided(
                    ui,
                    text.clone(),
                    theme::regular(theme::BODY),
                    theme::text(),
                    room,
                );
                shell::paint_line(ui, galley, left, y);
            }
            Cell::Dim(text) => {
                let galley = shell::elided(
                    ui,
                    text.clone(),
                    theme::regular(theme::BODY),
                    theme::muted(),
                    room,
                );
                shell::paint_line(ui, galley, left, y);
            }
            Cell::Hot(text) => {
                let galley = shell::elided(
                    ui,
                    text.clone(),
                    theme::regular(theme::BODY),
                    theme::hot(),
                    room,
                );
                shell::paint_line(ui, galley, left, y);
            }
            // Painted across the row by `row_overlay`.
            Cell::Group(_) => {}
            Cell::Seen { icon, text } => {
                theme::paint_icon(
                    ui,
                    *icon,
                    Pos2::new(left + 7.0, y),
                    14.0,
                    theme::text_soft(),
                );
                let galley = shell::elided(
                    ui,
                    text.clone(),
                    theme::regular(theme::BODY),
                    theme::text_soft(),
                    room - 22.0,
                );
                shell::paint_line(ui, galley, left + 22.0, y);
            }
            Cell::Name { text, tag } => {
                let tag = tag.as_ref().map(|tag| {
                    ui.painter().layout_job(theme::paint::spaced(
                        tag,
                        theme::semibold(10.0),
                        theme::faint(),
                        0.04,
                    ))
                });
                let tag_width = tag.as_ref().map_or(0.0, |tag| tag.size().x + 6.0);
                let galley = shell::elided(
                    ui,
                    text.clone(),
                    theme::semibold(theme::BODY),
                    theme::text(),
                    (room - tag_width).max(8.0),
                );
                let width = galley.size().x;
                shell::paint_line(ui, galley, left, y);
                if let Some(tag) = tag {
                    let height = tag.size().y;
                    ui.painter().galley(
                        Pos2::new(left + width + 6.0, y - height / 2.0 + 0.5),
                        tag,
                        Color32::PLACEHOLDER,
                    );
                }
            }
            Cell::Pair { text, aside } => {
                let first = shell::elided(
                    ui,
                    text.clone(),
                    theme::regular(theme::BODY),
                    theme::text_soft(),
                    room,
                );
                let width = first.size().x;
                shell::paint_line(ui, first, left, y);
                if !aside.is_empty() && room - width > 30.0 {
                    let dot = shell::galley(ui, " · ", theme::regular(theme::BODY), theme::faint());
                    let dot_width = dot.size().x;
                    shell::paint_line(ui, dot, left + width, y);
                    let second = shell::elided(
                        ui,
                        aside.clone(),
                        theme::regular(theme::BODY),
                        theme::muted(),
                        room - width - dot_width,
                    );
                    shell::paint_line(ui, second, left + width + dot_width, y);
                }
            }
            Cell::Value { text, dim, .. } => {
                let galley = shell::elided(
                    ui,
                    text.clone(),
                    theme::regular(theme::BODY),
                    if *dim {
                        theme::muted()
                    } else {
                        theme::text_soft()
                    },
                    room,
                );
                shell::paint_line(ui, galley, left, y);
            }
            Cell::Chain { chain, .. } => {
                if visible {
                    let clip = Rect::from_min_max(
                        Pos2::new(left, rect.top()),
                        Pos2::new(rect.right() - 4.0, rect.bottom()),
                    );
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(clip)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    child.set_clip_rect(clip.intersect(ui.clip_rect()));
                    shell::mini_chain_sized(&mut child, chain, 12.0, 6.0);
                }
            }
            Cell::Marker {
                family,
                model,
                solid,
                compact,
                hover,
            } => {
                if !family.is_empty() {
                    let marker =
                        theme::Marker::new(family, if *compact { "" } else { model }).solid(*solid);
                    let size = marker.size(ui);
                    marker.paint(
                        ui,
                        Rect::from_min_size(Pos2::new(left, y - size.y / 2.0), size),
                    );
                } else if !model.is_empty() {
                    let galley = shell::elided(
                        ui,
                        model.clone(),
                        theme::regular(12.0),
                        theme::muted(),
                        room,
                    );
                    shell::paint_line(ui, galley, left, y);
                }
                if !hover.is_empty() && visible {
                    let hover = hover.clone();
                    ui.interact(
                        rect.intersect(clip),
                        self.id.with(("marker", row, col)),
                        Sense::hover(),
                    )
                    .on_hover_text(hover);
                }
            }
            Cell::Stars { rating, editable } => {
                let (rating, editable) = (*rating, *editable);
                let pointer = ui.input(|i| i.pointer.hover_pos());
                let under = paint_stars(ui, y, left, rating, editable.then_some(pointer).flatten());
                if editable && visible {
                    // The stars take their own clicks, so rating a row does
                    // not also pick it.
                    let stars = Rect::from_min_max(
                        Pos2::new(left - 1.0, y - 9.0),
                        Pos2::new(left + 6.0 + 4.0 * 14.0 + 7.0, y + 9.0),
                    )
                    .intersect(clip);
                    let hit = ui
                        .interact(stars, self.id.with(("stars", row, col)), Sense::click())
                        .on_hover_text(
                            "Click a star to rate it; click its rating again to clear it",
                        );
                    if let (Some(star), true) = (under, hit.clicked()) {
                        // The rating it has already, clicked again, is
                        // taken away: the way to say "not rated".
                        let rating = if star == rating { 0 } else { star };
                        self.did.rated = Some((row, rating));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The crash this guards against: a column wide enough to pass the ceiling
    /// made a range whose min exceeded its max, and egui panics clamping into
    /// one. A fills column on a wide window is exactly that.
    #[test]
    fn a_column_may_never_be_capped_below_the_width_it_needs() {
        for width in [0.0, 90.0, 198.0, 799.9, 800.0, 800.1, 1007.75, 4000.0] {
            assert!(
                drag_ceiling(width) >= width,
                "ceiling {} is below the width {width} it is meant to cap",
                drag_ceiling(width)
            );
        }
    }

    /// And it still stops an ordinary column from being dragged off the screen.
    #[test]
    fn an_ordinary_column_still_stops_at_the_usual_place() {
        assert_eq!(drag_ceiling(190.0), 800.0);
    }

    #[test]
    fn sorting_keeps_row_state_with_its_row() {
        let mut grid = Grid {
            rows: vec![
                vec![Cell::Text("Zulu".to_owned())],
                vec![Cell::Text("alpha".to_owned())],
                vec![Cell::Text("Mike".to_owned())],
            ],
            chosen: vec![true, false, false],
            selected: Some(2),
            editing: Some((0, 0)),
            sort: (0, true),
            ..Default::default()
        };

        assert_eq!(grid.sort_rows(), vec![1, 2, 0]);
        assert_eq!(grid.rows[0][0].key(), SortKey::Text("alpha".to_owned()));
        assert_eq!(grid.selected, Some(1));
        assert_eq!(grid.editing, Some((2, 0)));
        assert_eq!(grid.chosen, vec![false, false, true]);
    }

    /// Stars and names sort the way they read: by rating, and by name
    /// whatever tag follows it.
    #[test]
    fn stars_and_names_sort_the_way_they_read() {
        let mut grid = Grid {
            rows: vec![
                vec![Cell::Stars {
                    rating: 4,
                    editable: true,
                }],
                vec![Cell::Stars {
                    rating: 1,
                    editable: true,
                }],
                vec![Cell::Stars {
                    rating: 5,
                    editable: true,
                }],
            ],
            sort: (0, false),
            ..Default::default()
        };
        assert_eq!(grid.sort_rows(), vec![2, 0, 1], "highest first, descending");
        let name = Cell::Name {
            text: "Glass Wall".into(),
            tag: Some("PRO".into()),
        };
        assert_eq!(name.key(), SortKey::Text("glass wall".into()));
    }
}
