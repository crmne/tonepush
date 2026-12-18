//! The device, on its own thread.
//!
//! Talking to the hardware blocks - a preset read is a dozen round trips - so
//! the session lives on a worker and the UI speaks to it through channels. The
//! worker owns it outright: the protocol is a strictly ordered stream, and two
//! callers would interleave transfers and desynchronise it.

use crate::backups::Why;
use std::sync::{
    mpsc::{self, Receiver, Sender},
    Arc, OnceLock,
};
use std::time::{Duration, Instant};

/// One slot on its way to the pedal: where it goes, and the preset that goes
/// there - its name and its document - or nothing, to empty the slot.
pub type SlotWrite = (i64, Option<(String, Vec<u8>)>);

/// How many impulse responses the pedal stores.
pub(crate) const IR_SLOTS: i64 = 128;

/// The first impulse response slot a list of occupied ones leaves free.
pub(crate) fn free_ir_slot(used: &[(i64, String)]) -> Option<i64> {
    (0..IR_SLOTS).find(|slot| !used.iter().any(|(taken, _)| taken == slot))
}

/// The tempos a preset can hold, in BPM. hx-usb refuses anything else, so
/// the editor checks against the same numbers before it asks.
pub(crate) const TEMPO: std::ops::RangeInclusive<f32> = 40.0..=240.0;

/// Whether the pedal would take this tempo.
pub(crate) fn tempo_fits(bpm: f32) -> bool {
    bpm.is_finite() && TEMPO.contains(&bpm)
}

/// What to say about a tempo that does not fit.
pub(crate) fn tempo_refusal() -> String {
    format!(
        "tempo must be between {} and {} BPM",
        TEMPO.start(),
        TEMPO.end()
    )
}

/// What the UI asks for.
pub enum Cmd {
    Connect,
    Disconnect,
    /// Let the pedal go and stop, once everything sent before this has run.
    /// The last thing the window sends: the process waits for the worker to
    /// finish rather than for a fixed moment.
    Quit,
    /// Read the whole pedal into a bundle directory.
    BackUp(std::path::PathBuf),
    /// The backup a connection takes: none when the bundle already matches a
    /// pedal backed up today, and it stops when `skip` is raised, keeping the
    /// bundle that was there.
    BackUpOnConnect {
        dir: std::path::PathBuf,
        skip: std::sync::Arc<std::sync::atomic::AtomicBool>,
    },
    /// Write a bundle back onto the pedal.
    RestoreAll(std::path::PathBuf),
    Rename {
        index: i64,
        name: String,
    },
    /// Rename the loaded preset, in whichever setlist holds it. The title
    /// bar's rename, which must not land on the same index of a setlist that
    /// is only being browsed.
    RenameLoaded(String),
    MoveBlock {
        from: usize,
        to: usize,
    },
    /// Move a block into the gap just before `before`, shifting the blocks
    /// between to close ranks - what dropping it there means.
    MoveBlockBefore {
        from: usize,
        before: usize,
    },
    ListIrs,
    SetTempo(f32),
    RenameSnapshot {
        index: usize,
        name: String,
    },
    /// Give a snapshot a colour: an index into HX Edit's `footswitchLED`
    /// list, 0 for Auto Color.
    SetSnapshotColour {
        index: usize,
        colour: i64,
    },
    ListSetlists,
    /// Put a block's bypass under MIDI, or take it back off. No CC number:
    /// the pedal picks one, and no captured message sets it.
    AssignMidi {
        block: i64,
        on: bool,
        /// Which CC drives it. Sent on every change, because the number rides
        /// the assignment itself for a bypass - there is no separate message
        /// to change it with.
        cc: i64,
    },
    /// Which CC drives an assigned *parameter*, which is its own opcode rather
    /// than part of the assignment.
    SetAssignCc {
        block: i64,
        param: i64,
        cc: i64,
    },
    /// Put a block's bypass under a footswitch, or take it off one.
    AssignBypassFootswitch {
        block: i64,
        switch: u8,
        on: bool,
    },
    /// Put a parameter under a controller, or `None` to take it off one.
    AssignParameter {
        block: i64,
        param: i64,
        source: Option<hx_proto::rpc::Source>,
    },
    /// Move one end of a controller's travel, normalised to 0.0-1.0.
    SetAssignRange {
        block: i64,
        param: i64,
        value: f32,
        high_end: bool,
    },
    /// What every footswitch is set to. Cheap: one round trip per switch, and
    /// a pedal has a handful.
    ReadSwitches,
    /// Change the footswitch itself rather than what it carries.
    EditSwitch {
        /// One-based, the way it is printed on the pedal.
        switch: u8,
        edit: SwitchEdit,
    },
    /// Load a WAV into the first impulse response slot the pedal reports
    /// free when the upload starts.
    LoadIr(std::path::PathBuf),
    ClearIr(i64),
    /// Read the device's favourite blocks.
    ListFavourites,
    /// Keep the block at this position as a favourite.
    SaveFavourite {
        block: i64,
        index: i64,
        name: String,
    },
    /// Forget a favourite.
    ClearFavourite(i64),
    /// Read an impulse response off the device and write it out as a WAV.
    SaveIr {
        slot: i64,
        file: std::path::PathBuf,
    },
    /// Rename an impulse response slot, leaving its samples alone.
    RenameIr {
        slot: i64,
        name: String,
    },
    SelectPreset(i64),
    /// Leave the loaded preset for another and, only once the device is
    /// there, carry out what was waiting on the switch: a copy, a paste, a
    /// load. With `save` the loaded preset is saved first, and a save that
    /// fails switches nothing. A switch that fails runs nothing after it, so
    /// what was meant for one preset cannot land on the one still loaded.
    Switch {
        index: i64,
        save: bool,
        then: Vec<Cmd>,
    },
    SelectSetlist(i64),
    /// Load a preset document into a chosen preset's edit buffer: put the
    /// device there first, then write the bytes. Save is the user's call.
    LoadDocument {
        dest: i64,
        bytes: Vec<u8>,
    },
    /// Load a symbolic tone into a chosen preset: clear the chain, then build
    /// it back block by block. Clearing first is what makes room - probed on
    /// hardware; a model set into a cleared slot is an ordinary edit.
    LoadSteps {
        dest: i64,
        name: String,
        blocks: Vec<ApplyBlock>,
    },
    /// Temporarily replace the loaded edit buffer with a cloud Tone. The
    /// worker keeps the exact document and history it displaced until the
    /// audition is either ended or deliberately kept.
    AuditionDocument {
        key: i64,
        name: String,
        bytes: Vec<u8>,
    },
    /// The symbolic `.hlx` counterpart to [`Self::AuditionDocument`].
    AuditionSteps {
        key: i64,
        name: String,
        blocks: Vec<ApplyBlock>,
    },
    /// Put back the edit buffer that was playing before the audition began.
    EndAudition,
    /// Leave the audition in the edit buffer as an ordinary unsaved edit.
    /// Save remains the person's explicit choice.
    KeepAudition,
    /// Play a model in a block's place, from the model browser. The first try
    /// puts the preset as it stands aside, with its undo state, so the tries
    /// can be put back exactly or kept as one step.
    TryModel {
        block: i64,
        model: u32,
        /// The cab that rides along, for an Amp+Cab. `None` for everything else.
        paired: Option<u32>,
    },
    /// Put the preset back as it was before the first try.
    PutBack,
    /// Keep what is being tried as an ordinary edit, one undo step.
    KeepTry,
    SelectBlock(i64),
    SetParam {
        block: i64,
        index: i64,
        value: f32,
        kind: hx_catalog::Kind,
    },
    SetEnabled {
        block: i64,
        enabled: bool,
    },
    SetModel {
        block: i64,
        model: u32,
        /// The cab that rides along, for an Amp+Cab. `None` for everything else.
        paired: Option<u32>,
    },
    SelectSnapshot(i64),
    ClearBlock(i64),
    /// Point an input or output somewhere else - opcode 42, the operation
    /// HX Edit's own routing clicks send.
    SetRouting {
        block: i64,
        to: i64,
    },
    /// Commit the edit buffer to the loaded preset.
    SavePreset,
    /// Copy the block in a slot, whole, for pasting into this preset or
    /// another. The worker holds it, so a paste always gets the latest copy.
    CopyBlock(usize),
    /// Put the copied block into a slot.
    PasteBlock(usize),
    /// Copy a snapshot's settings over another, keeping its name.
    CopySnapshot {
        from: usize,
        to: usize,
    },
    /// Re-attach a split or join: the fork or merge moves to sit just before
    /// `before` in the main line.
    MoveJunction {
        junction: usize,
        before: usize,
    },
    /// Put the preset back as it was before the last document edit.
    Undo,
    /// Add a block at a position, sliding whatever is there along.
    InsertBlock {
        at: usize,
        model: u32,
        /// The cab that rides along, for an Amp+Cab. `None` for everything else.
        paired: Option<u32>,
    },
    /// Put back what the last undo took away.
    Redo,
    /// Flip one of the device's global settings.
    SetSetting {
        id: i64,
        on: bool,
    },
    /// Read every global setting this program knows the name of.
    ReadSettings,
    /// Write one global setting, in whatever shape the device holds it.
    WriteSetting {
        id: i64,
        value: f32,
    },
    /// Read the loaded preset and hand back its bytes, for the clipboard or a
    /// file. The document is copied verbatim rather than rebuilt from what the
    /// UI shows, because a preset carries more than the UI models.
    CopyPreset,
    /// Write a whole preset document over the loaded one.
    PastePreset(Vec<u8>),
    /// Empty a slot back to the factory blank, the way HX Edit's restore blanks
    /// the slots a backup holds nothing for. This one writes flash.
    ClearPreset(i64),
    /// Read every preset in the setlist and hand the documents back, so the
    /// library can keep the whole pedal as a setlist.
    CaptureSetlist,
    /// Write a setlist back onto the pedal: for each slot, the name and the
    /// document, or nothing to empty it. Every one of these is a flash write.
    PushSetlist(Vec<SlotWrite>),
    /// [`Cmd::PushSetlist`] for a whole setlist from the library, by name, so
    /// the copy of the pedal set aside before it can say what replaced it.
    WriteSetlist {
        name: String,
        slots: Vec<SlotWrite>,
    },
}

/// One change to a footswitch's own settings.
///
/// The three things a footswitch is, apart from what it drives: what it is
/// called, what colour it lights, and whether it holds or toggles.
#[derive(Clone)]
pub enum SwitchEdit {
    /// A name to write under it, or nothing to go back to naming what it
    /// carries.
    Label(Option<String>),
    /// A colour by its place in HX Edit's list, or nothing for Auto Color.
    Colour(Option<i64>),
    /// Momentary holds while your foot is down; latching toggles.
    Momentary(bool),
}

/// What the worker reports.
pub enum Evt {
    Connected {
        device: String,
        presets: u16,
    },
    Disconnected,
    Presets(Vec<String>),
    Loaded {
        index: i64,
        name: String,
        firmware: String,
        tempo: Option<f32>,
        snapshots: Vec<String>,
        /// Which snapshot is active, as the document says. Picked here, on
        /// the pedal's footswitches or by loading a preset, this is the one
        /// the bar should light.
        snapshot: Option<usize>,
        /// Every snapshot in full: which blocks each turns on and its tempo,
        /// for the snapshot matrix.
        snapshot_details: Vec<hx_proto::preset::Snapshot>,
        chain: Vec<Block>,
        layout: hx_proto::preset::Layout,
        /// Everything a controller drives in this preset, every block at once.
        /// It comes out of the document the reload already read, so it costs
        /// nothing on the wire and is right about the travel, which opcode 36
        /// is not.
        assignments: Vec<hx_proto::preset::Assignment>,
        /// Whether the edit buffer differs from the stored preset. The worker
        /// owns this: a reload follows most edits, and a reload that reset the
        /// flag made Save go grey with changes still unsaved.
        dirty: bool,
    },
    /// The edit buffer has been committed to the preset.
    Saved,
    /// Which tone is temporarily in the edit buffer, by the key the editor
    /// gave it, or `None` once the original has been restored or the
    /// audition has been kept.
    Auditioning(Option<i64>),
    /// The tone asked to play under this key could not be played: it was
    /// unreadable, or the pedal refused it. Whatever was playing before, if
    /// anything, still is, as the [`Evt::Auditioning`] after it says.
    AuditionFailed(i64),
    /// An audition has put the edit buffer aside, and whether that buffer
    /// had changes not saved. The audition's own buffer reports clean, so
    /// without this a switch to another preset would not ask, and ending the
    /// audition on the way would put the changes back only to throw them
    /// away.
    AuditionPutAside {
        dirty: bool,
    },
    /// What every footswitch is set to, in order.
    Switches(Vec<hx_usb::Switch>),
    /// A backup or restore is running, and how far along it is (0.0 to 1.0).
    Working {
        what: String,
        progress: f32,
    },
    /// The connection's backup was skipped; the copy from `captured` (seconds
    /// since the epoch) is still the latest, when there is one.
    BackupSkipped {
        captured: Option<u64>,
    },
    /// The automatic backup taken earlier today still matches the pedal, so
    /// the connection did not read it again.
    BackupCurrent {
        captured: u64,
    },
    /// A backup finished, with where it went and what it holds.
    BackedUp {
        dir: std::path::PathBuf,
        presets: usize,
        settings: usize,
        irs: usize,
        /// Presets kept as the pedal stores them, which TonePush cannot read.
        unreadable: usize,
    },
    /// Whether the worker is in the middle of a device conversation. Edits
    /// take real round trips - a document write near a second - and a window
    /// that does nothing for a second looks broken.
    Busy(bool),
    /// How many steps can be undone and redone.
    History {
        undo: usize,
        redo: usize,
    },
    /// Global settings worth showing, read when a session opens.
    Settings {
        global_eq: bool,
    },
    /// Every named global setting and its current value, as a number: a switch
    /// reads 0 or 1, a choice its index, a number itself.
    SettingValues(Vec<(i64, f32)>),
    /// The loaded preset's bytes, in answer to `Cmd::CopyPreset`.
    Copied {
        name: String,
        blob: Vec<u8>,
    },
    Irs(Vec<(i64, String)>),
    /// The device's favourite blocks, as (index, name).
    Favourites(Vec<(i64, String)>),
    Setlists(Vec<String>),
    /// Which setlist the preset list shows, and which one holds the loaded
    /// preset. They differ while another setlist is being browsed, and then
    /// nothing in the list is the loaded preset.
    Setlist {
        showing: i64,
        loaded: i64,
    },
    /// Every preset in the setlist, as (name, document bytes). An empty slot
    /// comes back as `None` so the setlist can record that it is empty rather
    /// than silently shortening.
    CapturedSetlist(Vec<(String, Option<Vec<u8>>)>),
    Activity(String),
    /// A block was switched on or off at the pedal: a footswitch, or a
    /// snapshot taking its bypass along.
    PedalEnabled {
        block: i64,
        enabled: bool,
    },
    /// A control was turned at the pedal. The value is the parameter's
    /// native one, as a preset document holds it.
    PedalParam {
        block: i64,
        index: usize,
        value: f32,
    },
    Failed(String),
}

/// One slot as the UI needs it: enough to draw without holding the preset.
#[derive(Clone)]
pub struct Block {
    pub position: i64,
    /// Where an input or output is routed. `None` on everything else.
    pub routing: Option<i64>,
    /// What the slot is: an effect, or the path's input, output, split or join.
    pub kind: hx_proto::preset::Kind,
    pub model: u32,
    pub enabled: bool,
    pub values: Vec<f32>,
    /// The cab riding along with an amp, if any.
    pub paired: Option<u32>,
    pub paired_values: Vec<f32>,
}

/// One block of a symbolic tone, resolved and ready to apply: the model
/// number, whether it is engaged, and its parameter values by index.
#[derive(Debug, Clone)]
pub struct ApplyBlock {
    pub model: u32,
    pub enabled: bool,
    /// `(parameter index, native value, the catalog's kind for it)`.
    pub params: Vec<(i64, f32, hx_catalog::Kind)>,
}

/// Put a model in a slot, with or without a cab riding along.
///
/// One place so inserting and swapping cannot drift apart on which of the two
/// device calls they make.
fn place(
    device: &mut hx_usb::Session,
    block: i64,
    model: u32,
    paired: Option<u32>,
) -> hx_usb::Result<()> {
    match paired {
        Some(cab) => device.set_model_pair(block, model, cab),
        None => device.set_model(block, model),
    }
}

/// The drawable blocks of a preset document: everything the signal passes
/// through, in slot order. Shared by the worker's own view and the preview of
/// a preset file, so a file is drawn by the same rules as the loaded chain.
pub fn chain_of(preset: &hx_proto::Preset) -> Vec<Block> {
    preset
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind != hx_proto::preset::Kind::Empty)
        .map(|(position, slot)| Block {
            position: position as i64,
            routing: preset.routing(position),
            kind: slot.kind,
            model: slot.model.unwrap_or_default(),
            enabled: slot.enabled,
            values: slot.values.clone(),
            paired: slot.paired,
            paired_values: slot.paired_values.clone(),
        })
        .collect()
}

/// Connect the device worker's event channel to eframe's event loop.
///
/// The worker exists before eframe creates its context, so binding happens in
/// the app-creation callback. Once bound, a device event wakes a sleeping UI
/// immediately instead of waiting for a polling repaint.
#[derive(Clone, Default)]
pub struct RepaintSignal(Arc<OnceLock<egui::Context>>);

impl RepaintSignal {
    pub fn bind(&self, ctx: &egui::Context) {
        let _ = self.0.set(ctx.clone());
    }

    /// Whether `evt` should wake the UI, as it stands now.
    fn wanted(&self, evt: &Evt) -> bool {
        wakes(evt, self.0.get().is_some_and(activity_shown))
    }

    fn request(&self) {
        if let Some(ctx) = self.0.get() {
            ctx.request_repaint();
        }
    }
}

/// Where the UI says whether the pedal's activity view is on screen.
fn activity_shown_id() -> egui::Id {
    egui::Id::unique("tonepush-activity-shown")
}

/// Say whether the pedal's activity view was on screen this frame. The
/// worker reads it to decide whether a line of activity wakes the UI.
pub(crate) fn set_activity_shown(ctx: &egui::Context, shown: bool) {
    ctx.data_mut(|data| data.insert_temp(activity_shown_id(), shown));
}

fn activity_shown(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp(activity_shown_id()))
        .unwrap_or(false)
}

/// Whether an event from the worker wakes the UI. A line of activity only
/// fills the diagnostic log, which nothing else shows: the pedal's
/// chatter, which arrives while it sits idle, waits in the channel for the
/// next frame rather than redrawing the window for a log nobody sees.
fn wakes(evt: &Evt, activity_shown: bool) -> bool {
    !matches!(evt, Evt::Activity(_)) || activity_shown
}

#[derive(Clone)]
struct Events {
    tx: Sender<Evt>,
    repaint: RepaintSignal,
}

impl Events {
    fn send(&self, evt: Evt) {
        // Decided before the event moves into the channel, and woken after,
        // so the frame it wakes finds it there.
        let wanted = self.repaint.wanted(&evt);
        if self.tx.send(evt).is_ok() && wanted {
            self.repaint.request();
        }
    }
}

pub fn spawn() -> (Sender<Cmd>, Receiver<Evt>) {
    let (commands, events, _, _) = spawn_repainting();
    (commands, events)
}

/// The worker, with the signal that wakes the UI for its events and its
/// thread, so the process can wait for it to finish before it exits.
pub fn spawn_repainting() -> (
    Sender<Cmd>,
    Receiver<Evt>,
    RepaintSignal,
    std::thread::JoinHandle<()>,
) {
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (evt_tx, evt_rx) = mpsc::channel();
    let repaint = RepaintSignal::default();
    let events = Events {
        tx: evt_tx,
        repaint: repaint.clone(),
    };
    let thread = std::thread::spawn(move || Worker::new(cmd_rx, events, automatic_dir()).run());
    (cmd_tx, evt_rx, repaint, thread)
}

struct Worker {
    cmds: Receiver<Cmd>,
    events: Events,
    device: Option<hx_usb::Session>,
    /// Which setlist preset selections apply to.
    setlist: i64,
    /// Preset documents as they were before each document-level edit, newest
    /// last. Bounded - an undo history, not an archive.
    history: Vec<Vec<u8>>,
    /// States undone and therefore redoable, cleared by any fresh edit.
    future: Vec<Vec<u8>>,
    /// Whether the current burst of edits has already been snapshotted.
    ///
    /// Turning a knob is one edit per pixel of drag; a history entry each
    /// would be useless. One entry is taken for the first change after a load
    /// or a save, so undo steps back to the last known-good state - which is
    /// what "undo" means to someone who has just been turning knobs.
    snapshot_taken: bool,
    /// Whether the edit buffer differs from the stored preset. Kept here
    /// rather than in the UI because only the worker knows which reloads are
    /// fresh presets and which are edits taking effect.
    dirty: bool,
    /// The loaded preset as last read from the device - so a view built from
    /// a document we hold does not need a round trip to say which preset it
    /// is, and so a preset the pedal loaded by itself can be told apart from
    /// the one on screen.
    shown: Shown,
    /// Whether the pedal declined, after an announcement, to say which
    /// preset it has loaded, so the next poll asks again.
    recheck: bool,
    /// The values the editor itself wrote a moment ago, by block and, for a
    /// control, its index. The pedal announces a change the same way whoever
    /// made it, so an announcement of a value written here is taken for the
    /// echo of that write. Any other value came from the pedal.
    written: std::collections::HashMap<Control, Vec<(f32, Instant)>>,
    /// When the pedal last said it was recalling a snapshot and has not yet
    /// said it finished. The bypasses it announces in between are the
    /// snapshot's, not edits.
    recalling: Option<Instant>,
    /// Everything an audition temporarily displaces. Histories are moved here
    /// rather than copied: while a cloud Tone is sounding it is not an edit
    /// somebody can accidentally fold into their existing undo stack.
    audition: Option<Audition>,
    /// The preset as it was before the first model tried in the browser, with
    /// its undo state: what Put back restores and Keep makes one step of.
    trial: Option<Audition>,
    /// Where the automatic backup lives. Held rather than looked up, so a
    /// worker driven by tests cannot write a pretend pedal into the real one.
    automatic: Option<std::path::PathBuf>,
    /// A block copied out of a document, verbatim: model, values, the cab
    /// riding along and all.
    copied_block: Option<hx_proto::msgpack::Value>,
    /// Set by Quit: the loop stops once the command that set it has run.
    quitting: bool,
}

/// Which preset the editor is showing, as the device named it.
struct Shown {
    setlist: i64,
    /// The slot, or -1 before anything has been read.
    index: i64,
    name: String,
    /// The snapshot its document had active when it was last presented.
    snapshot: Option<usize>,
}

struct Audition {
    key: i64,
    original: Vec<u8>,
    dirty: bool,
    history: Vec<Vec<u8>>,
    future: Vec<Vec<u8>>,
    snapshot_taken: bool,
}

impl Worker {
    fn new(cmds: Receiver<Cmd>, events: Events, automatic: Option<std::path::PathBuf>) -> Worker {
        Worker {
            cmds,
            events,
            automatic,
            copied_block: None,
            quitting: false,
            device: None,
            setlist: 0,
            history: Vec::new(),
            future: Vec::new(),
            snapshot_taken: false,
            dirty: false,
            shown: Shown {
                setlist: 0,
                index: -1,
                name: String::new(),
                snapshot: None,
            },
            recheck: false,
            written: std::collections::HashMap::new(),
            recalling: None,
            audition: None,
            trial: None,
        }
    }

    fn slot_label(&self, index: i64) -> String {
        self.device.as_ref().map_or_else(
            || hx_proto::rpc::slot_label(index),
            |device| device.profile.slot_label(index),
        )
    }

    fn run(mut self) {
        let mut last_poll = Instant::now();
        loop {
            match self.cmds.recv_timeout(Duration::from_millis(120)) {
                Ok(cmd) => {
                    let (cmd, follow_up) = self.gather(cmd);
                    // Bracket the work so the UI can say the device is being
                    // spoken to; it only shows the state when it lasts.
                    self.send(Evt::Busy(true));
                    self.handle(cmd);
                    if let Some(next) = follow_up {
                        self.handle(next);
                    }
                    self.send(Evt::Busy(false));
                    if self.quitting {
                        return;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }

            // The device drops idle sessions, and it pushes front-panel
            // activity between our requests, so keep it fed and drain what it
            // sent.
            if last_poll.elapsed() > Duration::from_millis(700) {
                last_poll = Instant::now();
                self.poll();
            }
        }
    }

    /// Collapse a run of the same kind of request into its last one.
    ///
    /// Someone riding the preset list queues a select per click, and only
    /// the last one is where they meant to land; someone stepping through
    /// the library with the arrow keys queues an audition per row, and only
    /// the row they stopped on is the one they want to hear. Collapsing the
    /// run spares the device a switch, or a whole preset written, per step;
    /// a dozen switches stacked up is precisely the load that wedges it. The
    /// first request of another kind is handed back to follow.
    fn gather(&self, mut cmd: Cmd) -> (Cmd, Option<Cmd>) {
        let collapses = |cmd: &Cmd| -> u8 {
            match cmd {
                Cmd::SelectPreset(_) => 1,
                Cmd::AuditionDocument { .. } | Cmd::AuditionSteps { .. } => 2,
                _ => 0,
            }
        };
        let kind = collapses(&cmd);
        if kind == 0 {
            return (cmd, None);
        }
        while let Ok(next) = self.cmds.try_recv() {
            if collapses(&next) == kind {
                cmd = next;
            } else {
                return (cmd, Some(next));
            }
        }
        (cmd, None)
    }

    fn handle(&mut self, cmd: Cmd) {
        // Anything else done while models are being tried keeps the one
        // playing, as the shelf always did: what you hear is the edit. Only
        // Put back undoes the tries. ReadSwitches follows every presented
        // document and is not something done.
        if self.trial.is_some()
            && !matches!(
                &cmd,
                Cmd::TryModel { .. } | Cmd::PutBack | Cmd::KeepTry | Cmd::ReadSwitches
            )
        {
            self.keep_try();
        }
        // What leaves the loaded preset, or writes the pedal's memory, puts
        // an audition back first and then runs on the real preset. An edit
        // made while a tone plays stays in the audition: Put back still
        // restores what was set aside exactly, and Keep keeps what is heard.
        if self.audition.is_some() && ends_audition(&cmd) {
            self.end_audition();
        }
        match cmd {
            Cmd::Connect => self.connect(),
            Cmd::Disconnect => self.let_go(),
            Cmd::Quit => {
                // Everything sent before has run, and an audition was put
                // back above. Dropping the session drains and acknowledges
                // what the pedal still had to say.
                self.let_go();
                self.quitting = true;
            }
            Cmd::SelectPreset(index) => {
                self.select(index);
            }
            Cmd::Switch { index, save, then } => {
                if save && !self.save() {
                    // Nothing moved, but the editor moved its selection when
                    // it asked; what is still loaded puts it back.
                    return self.reload();
                }
                if self.select(index) {
                    for cmd in then {
                        self.handle(cmd);
                    }
                }
            }
            Cmd::SelectSetlist(index) => self.show_setlist(index),
            Cmd::LoadDocument { dest, bytes } => {
                // A document that does not land leaves the editor waiting
                // for it, and what is loaded now is the answer.
                if self.go_to(dest) && !self.paste(&bytes) {
                    self.reload();
                }
            }
            Cmd::LoadSteps { dest, name, blocks } => self.load_steps(dest, &name, &blocks),
            Cmd::AuditionDocument { key, name, bytes } => {
                self.audition_document(key, &name, &bytes)
            }
            Cmd::AuditionSteps { key, name, blocks } => self.audition_steps(key, &name, &blocks),
            Cmd::EndAudition => self.end_audition(),
            Cmd::KeepAudition => self.keep_audition(),
            Cmd::TryModel {
                block,
                model,
                paired,
            } => self.try_model(block, model, paired),
            Cmd::PutBack => self.put_back(),
            Cmd::KeepTry => self.keep_try(),
            Cmd::SelectBlock(block) => {
                self.run_on_device(|d| d.select_block(block));
            }
            Cmd::SetParam {
                block,
                index,
                value,
                kind,
            } => {
                self.snapshot();
                if let Some(native) = native(&kind.wire(value)) {
                    self.wrote((block, Some(index)), native);
                }
                if self.run_on_device(|d| d.set_param(block, index, kind.wire(value))) {
                    self.dirty = true;
                }
            }
            Cmd::SetEnabled { block, enabled } => {
                self.snapshot();
                self.wrote((block, None), f32::from(u8::from(enabled)));
                if self.run_on_device(|d| d.set_enabled(block, enabled)) {
                    self.dirty = true;
                }
            }
            Cmd::SetRouting { block, to } => {
                self.snapshot();
                if self.run_on_device(|d| d.set_routing(block, to)) {
                    self.dirty = true;
                    self.reload();
                }
            }
            Cmd::CopyBlock(slot) => {
                // The block itself, not where it was. A slot number pasted
                // later copied whatever had come to be there: the same slot
                // of whichever preset was loaded by then, or another block
                // once the chain had been rearranged.
                self.copied_block = self.read_settled().and_then(|p| p.copy_slot(slot));
                if self.copied_block.is_none() && self.device.is_some() {
                    self.send(Evt::Failed("there is no block there to copy".into()));
                }
            }
            Cmd::PasteBlock(to) => {
                let Some(block) = self.copied_block.clone() else {
                    return self.send(Evt::Failed("no block has been copied".into()));
                };
                self.edit_document(|p| {
                    p.paste_slot(to, &block)
                        .then_some(())
                        .ok_or("that slot cannot hold a block")
                });
            }
            Cmd::CopySnapshot { from, to } => {
                self.edit_document(|p| {
                    let snap = p.copy_snapshot(from).ok_or("no such snapshot")?;
                    p.paste_snapshot(to, &snap)
                        .then_some(())
                        .ok_or("could not write that snapshot")
                });
            }
            Cmd::Undo => self.step_history(true),
            Cmd::Redo => self.step_history(false),
            Cmd::InsertBlock { at, model, paired } => {
                use hx_proto::preset::Kind;

                // Two device operations, and no more: adjust the document if
                // the slot needs freeing or a branch needs attaching, then set
                // the model. Reloading in between lands a third round trip
                // while the device is still committing the write, which is
                // enough to jam it.
                let Some(mut preset) = self.read_settled() else {
                    return;
                };
                let original = preset.encode();

                // The gap before an endpoint or a junction means "at the end
                // of the lane that finishes here" - you cannot put a pedal on
                // the output itself, which is what asking for that slot did.
                let holds_blocks = preset
                    .slots
                    .get(at)
                    .is_some_and(|s| matches!(s.kind, Kind::Block | Kind::Empty));
                if preset
                    .lane_bounds(if holds_blocks { at } else { at.max(1) - 1 })
                    .is_none()
                {
                    return self.send(Evt::Failed("nothing can go there".into()));
                }
                // Between the blocks either side of the gap, sliding some along
                // only when there is no free slot between them.
                let Some(target) = preset.room_before(at) else {
                    return self.send(Evt::Failed(
                        "this row is full - remove a block first".into(),
                    ));
                };
                let moved = preset.encode() != original;

                // The first block on an empty branch should parallel the whole
                // line: fork just after the input, merge just before the
                // output. The device initialises the attach points itself when
                // the model lands - to zero, which parallels nothing - so ours
                // have to be written *after* the model, not before. Verified
                // against the hardware; later inserts leave them alone.
                let layout = preset.layout();
                let claim = layout
                    .paths
                    .iter()
                    .find(|p| {
                        p.split
                            .zip(p.join)
                            .is_some_and(|(s, j)| (s + 1..j).contains(&target))
                    })
                    .filter(|p| {
                        (p.split.unwrap() + 1..p.join.unwrap())
                            .all(|s| preset.slots.get(s).is_none_or(|s| s.model.is_none()))
                    })
                    .and_then(|p| Some((p.split?, p.join?, p.input? + 1, p.output?)));

                if moved && !self.run_on_device(|d| d.write_preset(&preset)) {
                    return;
                }

                if self.run_on_device(|d| place(d, target as i64, model, paired)) {
                    if let Some((split, join, fork_at, merge_at)) = claim {
                        self.run_on_device(|d| {
                            let mut p = d.read_preset()?;
                            if p.set_attach(split, fork_at) && p.set_attach(join, merge_at) {
                                d.write_preset(&p)?;
                            }
                            Ok(())
                        });
                    }
                    self.dirty = true;
                    self.history.push(original);
                    if self.history.len() > 32 {
                        self.history.remove(0);
                    }
                    self.future.clear();
                    self.report_history();
                    self.reload();
                } else if moved {
                    // The slide went out before the pedal refused the model:
                    // put the document back as it was, then show whatever the
                    // pedal holds. A session already lost makes the write a
                    // no-op, and the reload with it.
                    if let Some(original) = hx_proto::Preset::parse(&original) {
                        self.run_on_device(|d| d.write_preset(&original));
                    }
                    self.reload();
                }
            }
            Cmd::AssignBypassFootswitch { block, switch, on } => {
                self.snapshot();
                let ok = if on {
                    self.run_on_device(|d| d.assign_bypass_footswitch(block, switch))
                } else {
                    self.run_on_device(|d| d.unassign_bypass_footswitch(block, switch))
                };
                if ok {
                    self.dirty = true;
                    let verb = if on { "assigned to" } else { "taken off" };
                    self.send(Evt::Activity(format!("bypass {verb} footswitch {switch}")));
                    // Say so by showing it. The editor draws the switches from
                    // what the pedal reports rather than from what it just
                    // asked for, so a write that did not take does not leave a
                    // button looking as though it did.
                    if let Some(switches) = self.try_on_device(|d| d.switches()) {
                        self.send(Evt::Switches(switches));
                    }
                    // And by re-reading the document, which is where the rest
                    // of the editor gets its assignments from now.
                    self.reload();
                }
            }
            Cmd::AssignParameter {
                block,
                param,
                source,
            } => {
                self.snapshot();
                if self.run_on_device(|d| d.assign_parameter(block, param, source)) {
                    self.dirty = true;
                    self.send(Evt::Activity(match source {
                        Some(source) => format!("assigned to {}", source.label()),
                        None => "assignment removed".to_owned(),
                    }));
                    // A footswitch assignment changes what the switch carries,
                    // and the document says the rest.
                    if let Some(switches) = self.try_on_device(|d| d.switches()) {
                        self.send(Evt::Switches(switches));
                    }
                    self.reload();
                }
            }
            Cmd::SetAssignRange {
                block,
                param,
                value,
                high_end,
            } => {
                // Dragging an end streams a write per intermediate value, the
                // way the device's own editor does; no undo step per pixel.
                if self.run_on_device(|d| d.set_assign_range(block, param, value, high_end)) {
                    self.dirty = true;
                }
            }
            Cmd::ReadSwitches => {
                if let Some(switches) = self.try_on_device(|d| d.switches()) {
                    self.send(Evt::Switches(switches));
                }
            }
            Cmd::EditSwitch { switch, edit } => {
                self.snapshot();
                let ok = match &edit {
                    SwitchEdit::Label(label) => {
                        self.run_on_device(|d| d.set_switch_label(switch, label.as_deref()))
                    }
                    SwitchEdit::Colour(colour) => {
                        self.run_on_device(|d| d.set_switch_colour(switch, *colour))
                    }
                    SwitchEdit::Momentary(momentary) => {
                        self.run_on_device(|d| d.set_switch_momentary(switch, *momentary))
                    }
                };
                if ok {
                    self.dirty = true;
                    // Read it back rather than assume: what the pedal says the
                    // switch is now is the only thing worth drawing.
                    if let Some(switches) = self.try_on_device(|d| d.switches()) {
                        self.send(Evt::Switches(switches));
                    }
                }
            }
            Cmd::SetSetting { id, on } => {
                if self.run_on_device(|d| d.set_object(id, hx_proto::msgpack::Value::Bool(on))) {
                    self.send(Evt::Activity(format!("setting {id} is now {on}")));
                }
            }
            Cmd::ReadSettings => {
                let mut values = Vec::new();
                for setting in hx_proto::settings::SETTINGS {
                    if let Some(v) = self.try_on_device(|d| d.object(setting.id)) {
                        if let Some(number) = as_number(&v) {
                            values.push((setting.id, number));
                        }
                    }
                }
                self.send(Evt::SettingValues(values));
            }
            Cmd::WriteSetting { id, value } => {
                // The device refuses a value of the wrong type, so it goes back
                // shaped like whatever it currently holds.
                let Some(current) = self.try_on_device(|d| d.object(id)) else {
                    return;
                };
                let Some(shaped) = shape_setting_value(&current, value) else {
                    self.send(Evt::Failed(format!(
                        "setting {id} has a value type that cannot be edited"
                    )));
                    return;
                };
                if self.run_on_device(|d| d.set_object(id, shaped)) {
                    let name = hx_proto::settings::setting(id)
                        .map(|s| s.name)
                        .unwrap_or("setting");
                    self.send(Evt::Activity(format!("{name} is now {value}")));
                }
            }
            // Asked for as the pedal connects, or to a file of the person's
            // choosing, where there is nothing to set aside.
            Cmd::BackUp(dir) => self.back_up(&dir, &Why::Connected, None),
            Cmd::BackUpOnConnect { dir, skip } => self.back_up_on_connect(&dir, &skip),
            Cmd::RestoreAll(dir) => self.restore_all(&dir),
            Cmd::SavePreset => {
                self.save();
            }
            Cmd::CopyPreset => {
                if let Some(blob) = self.preset_bytes() {
                    let name = self.preset_name();
                    self.send(Evt::Copied { name, blob });
                }
            }
            Cmd::PastePreset(blob) => {
                self.paste(&blob);
            }
            Cmd::CaptureSetlist => self.capture_setlist(),
            Cmd::PushSetlist(slots) => self.push_setlist(slots, None),
            Cmd::WriteSetlist { name, slots } => self.push_setlist(slots, Some(name)),
            Cmd::ClearPreset(index) => {
                let setlist = self.setlist;
                if self.run_on_device(|d| d.clear_preset_at(setlist, index)) {
                    // Same care as a rename: `clear_preset_at` paces its own
                    // flash commit, so the list read lands on a settled device.
                    // Unlike a rename this does change the document, so the
                    // loaded preset is read back too - but only if it is the one
                    // that was emptied.
                    if let Some(names) = self.try_on_device(|d| d.presets(setlist)) {
                        self.send(Evt::Presets(names));
                    }
                    if (self.shown.setlist, self.shown.index) == (setlist, index) {
                        self.reload();
                    }
                    self.send(Evt::Activity(format!("emptied {}", self.slot_label(index))));
                }
            }
            Cmd::ClearBlock(block) => {
                // Removing a pedal deserves its own undo step, not a shared
                // one with whatever knob was last turned.
                let recorded = self.record_history();
                if self.run_on_device(|d| d.clear_block(block)) {
                    self.dirty = true;
                    self.reload();
                } else if recorded {
                    self.history.pop();
                    self.report_history();
                }
            }
            Cmd::SelectSnapshot(index) => {
                // Read back either way: the bar lit the snapshot it asked
                // for, and a refusal leaves another one active.
                self.run_on_device(|d| d.select_snapshot(index));
                self.reload();
            }
            Cmd::Rename { index, name } => self.rename(self.setlist, index, &name),
            Cmd::RenameLoaded(name) => {
                // The loaded preset, wherever it is: the list may be showing
                // another setlist, where the same index is somebody else's.
                let (setlist, index) = (self.shown.setlist, self.shown.index);
                if index >= 0 {
                    self.rename(setlist, index, &name);
                }
            }
            Cmd::MoveBlock { from, to } => {
                self.edit_document(|p| {
                    p.move_slot(from, to)
                        .then_some(())
                        .ok_or("that block cannot move there")
                });
            }
            Cmd::MoveBlockBefore { from, before } => {
                self.edit_document(|p| {
                    // A block dropped onto an empty branch claims the whole
                    // line, the same as adding one there - and because this is
                    // a document move rather than a model change, the claim
                    // rides in the same write with nothing to reset it.
                    let layout = p.layout();
                    if let Some(path) = layout.paths.iter().find(|path| {
                        path.split
                            .zip(path.join)
                            .is_some_and(|(s, j)| (s + 1..j).contains(&before))
                    }) {
                        let (split, join) = (path.split.unwrap(), path.join.unwrap());
                        let vacant = (split + 1..join)
                            .all(|s| p.slots.get(s).is_none_or(|x| x.model.is_none()));
                        if vacant {
                            if let (Some(input), Some(output)) = (path.input, path.output) {
                                p.set_attach(split, input + 1);
                                p.set_attach(join, output);
                            }
                        }
                    }
                    p.insert_slot(from, before)
                        .then_some(())
                        .ok_or("there is no room for it there")
                });
            }
            Cmd::MoveJunction { junction, before } => {
                self.edit_document(|p| {
                    p.set_attach(junction, before)
                        .then_some(())
                        .ok_or("only a fork or merge can be moved")
                });
            }
            Cmd::SetTempo(bpm) => {
                // Checked before the undo step is taken: a tempo the pedal will
                // not store is not an edit, and recording one left a step
                // that undid nothing.
                if !tempo_fits(bpm) {
                    return self.send(Evt::Failed(tempo_refusal()));
                }
                self.snapshot();
                if self.run_on_device(|d| d.set_tempo(bpm)) {
                    self.dirty = true;
                    self.reload();
                }
            }
            Cmd::RenameSnapshot { index, name } => {
                self.snapshot();
                if self.run_on_device(|d| d.rename_snapshot(index, &name)) {
                    self.dirty = true;
                    self.reload();
                }
            }
            Cmd::SetSnapshotColour { index, colour } => {
                self.edit_document(|p| {
                    p.set_snapshot_colour(index, colour)
                        .then_some(())
                        .ok_or("that snapshot cannot take that colour")
                });
            }
            Cmd::AssignMidi { block, on, cc } => {
                self.snapshot();
                if self.run_on_device(|d| d.assign_bypass_midi(block, on.then_some(cc))) {
                    self.dirty = true;
                    self.reload();
                }
            }
            Cmd::SetAssignCc { block, param, cc } => {
                self.snapshot();
                if self.run_on_device(|d| d.set_assign_cc(block, param, cc)) {
                    self.dirty = true;
                    self.reload();
                }
            }
            Cmd::ListSetlists => {
                if let Some(names) = self.try_on_device(|d| d.setlists()) {
                    self.send(Evt::Setlists(names));
                }
            }
            Cmd::ListIrs => {
                if let Some(slots) = self.try_on_device(|d| d.irs()) {
                    self.send(Evt::Irs(slots));
                }
            }
            Cmd::LoadIr(file) => self.load_ir(&file),
            Cmd::ListFavourites => {
                if let Some(list) = self.try_on_device(|d| d.favourites()) {
                    self.send(Evt::Favourites(list));
                }
            }
            Cmd::SaveFavourite { block, index, name } => {
                if self.run_on_device(|d| d.save_favourite(block, index, &name)) {
                    self.send(Evt::Activity(format!("kept {name}")));
                    self.handle(Cmd::ListFavourites);
                }
            }
            Cmd::ClearFavourite(index) => {
                if self.run_on_device(|d| d.clear_favourite(index)) {
                    self.handle(Cmd::ListFavourites);
                }
            }
            Cmd::SaveIr { slot, file } => match self.try_on_device(|d| d.read_ir(slot)) {
                Some(Some((name, samples))) => match crate::wav::write(&file, &samples, 48_000) {
                    Ok(()) => {
                        self.send(Evt::Activity(format!("saved {name} to {}", file.display())))
                    }
                    Err(e) => self.send(Evt::Failed(e.to_string())),
                },
                Some(None) => self.send(Evt::Failed("that slot is empty".into())),
                None => {}
            },
            Cmd::RenameIr { slot, name } => {
                if self.run_on_device(|d| d.rename_ir(slot, &name)) {
                    self.handle(Cmd::ListIrs);
                }
            }
            Cmd::ClearIr(slot) => {
                if self.run_on_device(|d| d.clear_ir(slot)) {
                    self.handle(Cmd::ListIrs);
                }
            }
            Cmd::SetModel {
                block,
                model,
                paired,
            } => {
                self.snapshot();
                if self.run_on_device(|d| place(d, block, model, paired)) {
                    self.dirty = true;
                    self.reload();
                }
            }
        }
    }

    fn connect(&mut self) {
        let found = match hx_usb::list() {
            Ok(devices) => devices.into_iter().next(),
            Err(e) => return self.send(Evt::Failed(e.to_string())),
        };
        let Some(found) = found else {
            return self.send(Evt::Failed(
                "No HX device found - check the USB cable.".into(),
            ));
        };
        // `Found::open` owns the one narrow retry for an opening-handshake
        // timeout. Retrying the whole call here as well used to turn one
        // failure into as many as four fresh sessions, including retries for
        // errors such as a claimed USB interface that cannot improve by
        // immediately opening it again.
        match found.open() {
            Ok(session) => self.opened(session),
            Err(e) => self.send(Evt::Failed(e.to_string())),
        }
    }

    /// Start working with a session that has just been opened.
    fn opened(&mut self, session: hx_usb::Session) {
        let profile = session.profile;
        self.device = Some(session);
        // A fresh session starts with a clean slate: whatever history or
        // audition was kept belongs to whatever was connected before.
        self.forget_history();
        self.forget_audition();
        self.trial = None;
        self.dirty = false;
        self.send(Evt::Connected {
            device: profile.name.to_owned(),
            presets: profile.presets,
        });
        // Load the chain first: it is the view the user is looking at.
        // The name list is a nicety and rides on the control channel,
        // which is the flakier of the two.
        self.reload();
        if let Some(hx_proto::msgpack::Value::Bool(on)) =
            self.try_optional_on_device(|device| device.object(203))
        {
            self.send(Evt::Settings { global_eq: on });
        }
        if self.device.is_none() {
            return;
        }
        // The list opens on the setlist the pedal is playing from, which on a
        // device with several is not necessarily the first.
        self.setlist = self.shown.setlist.max(0);
        let setlist = self.setlist;
        // The name list rides on the flakier control channel, so give
        // it the same second chance the session itself gets.
        let names = self
            .try_on_device(|d| d.presets(setlist))
            .or_else(|| self.try_on_device(|d| d.presets(setlist)));
        self.send_setlist();
        if let Some(names) = names {
            self.send(Evt::Presets(names));
        }
    }

    fn rename(&mut self, setlist: i64, index: i64, name: &str) {
        if self.run_on_device(|d| d.rename_preset(setlist, index, name)) {
            // rename_preset paces the flash commit itself, so this list
            // read lands on a settled device. Crucially there is no
            // reload: a rename changes only a slot's label, never the
            // loaded document, and reloading here raced the commit - a
            // burst of renames stacking read-backs onto in-flight writes
            // is exactly what once wedged the pedal into a factory reset.
            // Only the list on screen is read again; another setlist's
            // names are not what it shows.
            if setlist == self.setlist {
                if let Some(names) = self.try_on_device(|d| d.presets(setlist)) {
                    self.send(Evt::Presets(names));
                }
            }
            if (self.shown.setlist, self.shown.index) == (setlist, index) {
                self.shown.name = name.to_owned();
            }
        }
    }

    /// Show another setlist's presets. Nothing on the pedal changes: the
    /// loaded preset stays loaded until one in this list is picked.
    fn show_setlist(&mut self, setlist: i64) {
        if setlist < 0 {
            return;
        }
        // Which setlist goes first: the editor takes a list for the loaded
        // preset's own only when it knows that is what it is showing, and
        // names arriving ahead of the change put a browsed slot's name in
        // the title.
        match self.try_on_device(|d| d.presets(setlist)) {
            Some(names) => {
                self.setlist = setlist;
                self.send_setlist();
                self.send(Evt::Presets(names));
            }
            None => self.send_setlist(),
        }
    }

    fn send_setlist(&self) {
        self.send(Evt::Setlist {
            showing: self.setlist,
            loaded: self.shown.setlist,
        });
    }

    /// Let go of the pedal, and of what only meant something while it was
    /// held.
    ///
    /// An audition is the one that matters. What it restores is an edit
    /// buffer read from this session, and kept past it, it was written back
    /// over whatever the next session had loaded the first time anything
    /// was clicked after reconnecting.
    fn let_go(&mut self) {
        self.device = None;
        self.forget_audition();
        self.trial = None;
        // A block from this pedal may not fit the next one.
        self.copied_block = None;
        self.send(Evt::Disconnected);
    }

    /// Drop an audition without restoring anything, for when there is no
    /// edit buffer left that it could be restored into.
    fn forget_audition(&mut self) {
        if self.audition.take().is_some() {
            self.send(Evt::Auditioning(None));
        }
    }

    /// Put an audition back after a step of ending it failed, so that a
    /// later attempt can finish the job - unless the failure took the
    /// session with it.
    fn hold_audition(&mut self, audition: Audition) {
        if self.device.is_some() {
            self.audition = Some(audition);
        } else {
            self.send(Evt::Auditioning(None));
        }
    }

    /// Remember the preset as it stands, unless this burst already did.
    fn snapshot(&mut self) {
        if self.snapshot_taken {
            return;
        }
        if self.record_history() {
            self.snapshot_taken = true;
        }
    }

    /// Push the preset as it stands onto the undo stack, unconditionally.
    /// Returns whether there was a preset to record.
    fn record_history(&mut self) -> bool {
        let Some(document) = self.try_on_device(|device| device.read_preset()) else {
            return false;
        };
        self.history.push(document.encode());
        if self.history.len() > 32 {
            self.history.remove(0);
        }
        // A fresh edit is a new branch; anything undone is unreachable now.
        self.future.clear();
        self.report_history();
        true
    }

    /// Drop the whole history, for when what it records no longer exists.
    fn forget_history(&mut self) {
        self.history.clear();
        self.future.clear();
        self.snapshot_taken = false;
        self.report_history();
    }

    fn report_history(&self) {
        self.events.send(Evt::History {
            undo: self.history.len(),
            redo: self.future.len(),
        });
    }

    /// Move one step back or forward through the document history.
    fn step_history(&mut self, back: bool) {
        let document = if back {
            self.history.last()
        } else {
            self.future.last()
        }
        .cloned();
        let Some(document) = document else {
            let what = if back { "undo" } else { "redo" };
            return self.send(Evt::Activity(format!("nothing to {what}")));
        };
        let Some(preset) = hx_proto::Preset::parse(&document) else {
            if back {
                self.history.pop();
            } else {
                self.future.pop();
            }
            self.report_history();
            return self.send(Evt::Failed("the history is corrupt".into()));
        };
        // Keep the current state on the other stack so the step is reversible.
        let Some(current) = self.try_on_device(|device| device.read_preset()) else {
            return;
        };
        if self.run_on_device(|d| d.write_preset(&preset)) {
            if back {
                self.history.pop();
                self.future.push(current.encode());
            } else {
                self.future.pop();
                self.history.push(current.encode());
            }
            // The buffer now differs from the stored preset - almost always,
            // and "save available after undo" errs on the side of not losing
            // the state someone deliberately stepped to.
            self.dirty = true;
            self.send(Evt::Activity(if back { "undone" } else { "redone" }.into()));
            self.report_history();
            self.present(&preset);
        }
    }

    /// Apply a change to the whole preset document, keeping an undo step.
    ///
    /// Document edits are all-or-nothing: the device takes the new document or
    /// the preset is lost, so the original is kept first and only a successful
    /// modification is sent.
    fn edit_document<F>(&mut self, change: F)
    where
        F: FnOnce(&mut hx_proto::Preset) -> Result<(), &'static str>,
    {
        // Settled: this read may land while the previous edit's write is
        // still committing, and a quick second drag deserves patience too.
        let Some(mut preset) = self.read_settled() else {
            return;
        };
        let original = preset.encode();
        if let Err(why) = change(&mut preset) {
            return self.send(Evt::Failed(why.into()));
        }
        if self.run_on_device(|d| d.write_preset(&preset)) {
            self.dirty = true;
            // Bounded: this is an undo history, not an archive.
            self.history.push(original);
            if self.history.len() > 32 {
                self.history.remove(0);
            }
            // A fresh edit is a new branch; anything undone is unreachable now.
            self.future.clear();
            self.report_history();
            // What was written is what there is - no read-back to race.
            self.present(&preset);
        }
    }

    /// The loaded preset's name, or an empty string if the device will not say.
    fn preset_name(&mut self) -> String {
        self.try_on_device(|device| device.preset_info())
            .map(|(_, _, name)| name)
            .unwrap_or_default()
    }

    /// The loaded preset exactly as the device holds it.
    fn preset_bytes(&mut self) -> Option<Vec<u8>> {
        self.try_on_device(|device| device.read_preset())
            .map(|preset| preset.encode())
    }

    /// Load a WAV into the first slot the pedal reports free.
    ///
    /// The slot is chosen here, from the pedal's own list, as the upload
    /// starts. Chosen by the editor from the list it had last heard, several
    /// files dropped at once all went to one slot, each over the last, and a
    /// list not heard yet sent a file to the first slot whatever it held.
    fn load_ir(&mut self, file: &std::path::Path) {
        // The file first: one that does not read never reaches the pedal.
        let prepared = crate::wav::read(file)
            .and_then(|wav| hx_usb::ir::prepare(&wav.samples, wav.sample_rate));
        let samples = match prepared {
            Ok(samples) => samples,
            Err(e) => return self.send(Evt::Failed(e.to_string())),
        };
        let name = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("impulse")
            .chars()
            .take(20)
            .collect::<String>();
        let Some(used) = self.try_on_device(|d| d.irs()) else {
            return;
        };
        let Some(slot) = free_ir_slot(&used) else {
            self.send(Evt::Irs(used));
            return self.send(Evt::Failed("every impulse response slot is in use".into()));
        };
        if self.run_on_device(|d| d.upload_ir(slot, &name, &samples)) {
            self.send(Evt::Activity(format!(
                "loaded {name} into impulse response slot {}",
                slot + 1
            )));
        }
        // Whatever happened, the list is the pedal's again.
        self.handle(Cmd::ListIrs);
    }

    /// Commit the edit buffer to the loaded preset. Returns whether it did.
    fn save(&mut self) -> bool {
        let Some((setlist, index, name)) = self.try_on_device(|d| d.preset_info()) else {
            if self.device.is_some() {
                self.send(Evt::Failed("no preset loaded".into()));
            }
            return false;
        };
        if !self.run_on_device(|d| d.save_preset(setlist, index, &name)) {
            return false;
        }
        self.dirty = false;
        self.send(Evt::Activity(format!("saved {name}")));
        // The saved state is the new baseline to undo back to.
        self.snapshot_taken = false;
        // The automatic backup follows the save, so the copy on disk is never
        // older than the last thing you did. One preset is milliseconds, which
        // is why this can be silent. It goes before the news of the save
        // rather than after, because the editor reads that bundle to know
        // what the pedal is holding, and a stale answer would show up as a
        // dot saying the opposite of the truth.
        self.back_up_one(setlist, index);
        self.send(Evt::Saved);
        true
    }

    /// Load a preset, leaving the old one's edit buffer and history behind.
    ///
    /// The editor moves its selection when it asks, so a switch that does
    /// not happen is answered by presenting what is still loaded. Otherwise
    /// the list sat on a preset the pedal never reached, its spinner never
    /// stopped, and a rename from the title went to the wrong slot.
    fn select(&mut self, index: i64) -> bool {
        let setlist = self.setlist;
        if !self.run_on_device(|d| d.select_preset(setlist, index)) {
            self.reload();
            return false;
        }
        // The history belongs to the preset it was recorded on. Kept across
        // a switch, undo would write the previous preset's document over the
        // new one.
        self.forget_history();
        self.dirty = false;
        self.reload();
        true
    }

    /// Put the device on `dest` so a load lands there, not over the open
    /// preset. A no-op when it is already the one loaded.
    fn go_to(&mut self, dest: i64) -> bool {
        let current = self.try_on_device(|device| device.preset_info());
        if self.device.is_none() {
            return false;
        }
        let setlist = self.setlist;
        if current.is_some_and(|(at, index, _)| (at, index) == (setlist, dest)) {
            return true;
        }
        if !self.run_on_device(|d| d.select_preset(setlist, dest)) {
            // The editor shows a load under way; what is still loaded is
            // the answer to it.
            self.reload();
            return false;
        }
        // The history belongs to the preset it was recorded on.
        self.forget_history();
        self.dirty = false;
        // And what is presented next belongs to this one. A load shows the
        // document it wrote without reading it back, so without this it went
        // out under the previous preset's slot and name.
        if let Some(info) = self.try_on_device(|device| device.preset_info()) {
            self.adopt(info);
        }
        true
    }

    /// Load a symbolic tone: clear the chain, then build it back block by
    /// block. The recipe is hardware-proven: clearing first is what makes
    /// room, and a model set into a cleared slot is an ordinary edit. One
    /// history step covers the whole load, so undo puts the chain back.
    fn load_steps(&mut self, dest: i64, name: &str, blocks: &[ApplyBlock]) {
        if !self.go_to(dest) {
            return;
        }
        let recorded = self.record_history();
        match self.apply_steps(blocks) {
            Ok(()) => {
                self.dirty = true;
                self.send(Evt::Activity(format!("loaded {name}; Save keeps it")));
                self.reload();
            }
            Err(why) => {
                self.send(Evt::Failed(why));
                if recorded {
                    // Put the chain back the way it was.
                    self.step_history(true);
                }
            }
        }
    }

    /// Capture the loaded edit buffer and its undo state once, before the
    /// first cloud Tone replaces it. Moving between audition rows keeps this
    /// same baseline so Done always returns to the sound heard before browsing.
    fn begin_audition(&mut self) -> bool {
        if self.audition.is_some() {
            return true;
        }
        let Some(original) = self.preset_bytes() else {
            return false;
        };
        self.send(Evt::AuditionPutAside { dirty: self.dirty });
        self.audition = Some(Audition {
            key: -1,
            original,
            dirty: self.dirty,
            history: std::mem::take(&mut self.history),
            future: std::mem::take(&mut self.future),
            snapshot_taken: self.snapshot_taken,
        });
        self.snapshot_taken = false;
        self.report_history();
        true
    }

    fn audition_document(&mut self, key: i64, name: &str, bytes: &[u8]) {
        let Some(preset) = hx_proto::Preset::parse(bytes) else {
            self.send(Evt::Failed(format!("{name} is not a readable preset")));
            return self.send(Evt::AuditionFailed(key));
        };
        let stepping = self.audition.is_some();
        if !self.begin_audition() {
            return self.send(Evt::AuditionFailed(key));
        }
        if self.run_on_device(|device| device.write_preset(&preset)) {
            if stepping {
                self.drop_audition_edits();
            }
            self.dirty = false;
            if let Some(audition) = self.audition.as_mut() {
                audition.key = key;
            }
            self.present(&preset);
            self.send(Evt::Auditioning(Some(key)));
            self.send(Evt::Activity(format!("auditioning {name}")));
        } else {
            self.send(Evt::AuditionFailed(key));
            self.send(Evt::Auditioning(self.audition.as_ref().map(|a| a.key)));
        }
    }

    fn audition_steps(&mut self, key: i64, name: &str, blocks: &[ApplyBlock]) {
        let stepping = self.audition.is_some();
        if !self.begin_audition() {
            return self.send(Evt::AuditionFailed(key));
        }
        if let Err(why) = self.apply_steps(blocks) {
            self.send(Evt::Failed(why));
            self.send(Evt::AuditionFailed(key));
            self.end_audition();
            return;
        }
        let Some(preset) = self.read_settled() else {
            self.send(Evt::AuditionFailed(key));
            self.end_audition();
            return;
        };
        if stepping {
            self.drop_audition_edits();
        }
        self.dirty = false;
        if let Some(audition) = self.audition.as_mut() {
            audition.key = key;
        }
        self.present(&preset);
        self.send(Evt::Auditioning(Some(key)));
        self.send(Evt::Activity(format!("auditioning {name}")));
    }

    /// Another tone took the audition's place: the edits made to the one
    /// before, and their undo steps, went with it.
    fn drop_audition_edits(&mut self) {
        self.history.clear();
        self.future.clear();
        self.snapshot_taken = false;
        self.report_history();
    }

    /// Restore the captured document byte-for-byte and reinstate the undo
    /// stacks exactly as they were before discovery began.
    fn end_audition(&mut self) {
        let Some(audition) = self.audition.take() else {
            return;
        };
        let Some(original) = hx_proto::Preset::parse(&audition.original) else {
            self.hold_audition(audition);
            return self.send(Evt::Failed(
                "the preset saved before audition is unreadable".into(),
            ));
        };
        if !self.run_on_device(|device| device.write_preset(&original)) {
            self.hold_audition(audition);
            return;
        }
        self.dirty = audition.dirty;
        self.history = audition.history;
        self.future = audition.future;
        let snapshot_taken = audition.snapshot_taken;
        self.report_history();
        self.present(&original);
        self.snapshot_taken = snapshot_taken;
        self.send(Evt::Auditioning(None));
        self.send(Evt::Activity(
            "restored the sound from before the audition".into(),
        ));
    }

    /// Turn the temporary sound into a normal edit. Its displaced preset is
    /// the next undo step, so even this deliberate handoff remains reversible.
    fn keep_audition(&mut self) {
        let Some(audition) = self.audition.take() else {
            return;
        };
        let Some(current) = self.read_settled() else {
            self.hold_audition(audition);
            return;
        };
        self.history = audition.history;
        self.future.clear();
        self.history.push(audition.original);
        if self.history.len() > 32 {
            self.history.remove(0);
        }
        self.snapshot_taken = false;
        self.dirty = true;
        self.report_history();
        self.present(&current);
        self.send(Evt::Auditioning(None));
        self.send(Evt::Activity(
            "kept the audition in the edit buffer; Save writes it".into(),
        ));
    }

    /// Play a model in a block's place. The first try puts the preset as it
    /// stands aside with its undo state, so Put back can restore it byte for
    /// byte and Keep can make all the tries one step.
    fn try_model(&mut self, block: i64, model: u32, paired: Option<u32>) {
        if self.trial.is_none() {
            let Some(original) = self.preset_bytes() else {
                return;
            };
            self.trial = Some(Audition {
                key: -1,
                original,
                dirty: self.dirty,
                history: std::mem::take(&mut self.history),
                future: std::mem::take(&mut self.future),
                snapshot_taken: self.snapshot_taken,
            });
            self.report_history();
        }
        if self.run_on_device(|d| place(d, block, model, paired)) {
            self.dirty = true;
            self.reload();
        }
    }

    /// Restore the preset from before the first try, and its undo state.
    fn put_back(&mut self) {
        let Some(trial) = self.trial.take() else {
            return;
        };
        let Some(original) = hx_proto::Preset::parse(&trial.original) else {
            // Nothing to restore from: what is playing stays, as a kept try.
            self.trial = Some(trial);
            self.keep_try();
            return self.send(Evt::Failed(
                "the preset from before the tries is unreadable".into(),
            ));
        };
        if !self.run_on_device(|device| device.write_preset(&original)) {
            // Kept to try again, unless the session went with it.
            if self.device.is_some() {
                self.trial = Some(trial);
            }
            return;
        }
        self.dirty = trial.dirty;
        self.history = trial.history;
        self.future = trial.future;
        let snapshot_taken = trial.snapshot_taken;
        self.report_history();
        self.present(&original);
        self.snapshot_taken = snapshot_taken;
        self.send(Evt::Activity("put the block back".into()));
    }

    /// Keep what is being tried: the preset from before the first try is the
    /// next undo step, so even this stays reversible.
    fn keep_try(&mut self) {
        let Some(trial) = self.trial.take() else {
            return;
        };
        self.history = trial.history;
        self.future.clear();
        self.history.push(trial.original);
        if self.history.len() > 32 {
            self.history.remove(0);
        }
        self.snapshot_taken = false;
        self.report_history();
    }

    /// Clear every block, then set each of the tone's blocks into the run of
    /// slots after the endpoints, with its parameters and bypass state.
    fn apply_steps(&mut self, blocks: &[ApplyBlock]) -> Result<(), String> {
        let preset = self.read_settled().ok_or("the device stopped answering")?;
        for (position, slot) in preset.slots.iter().enumerate() {
            if slot.kind == hx_proto::preset::Kind::Block && slot.model.is_some() {
                let p = position as i64;
                if !self.run_on_device(|d| d.clear_block(p)) {
                    return Err(format!("could not clear block {position}"));
                }
            }
        }

        // The clears are writes the device commits at its own pace, and a
        // request that lands mid-commit is refused. Reading the preset back
        // is the barrier that proves it is ready for more.
        let _ = self.read_settled();

        // The block run follows the input and ends at the output - probed on
        // hardware: an HX Stomp carries its input at slot 0, blocks across
        // slots 1 to 8, and the output after them.
        let layout = preset.layout();
        let path = layout
            .paths
            .first()
            .ok_or("this preset has no signal path")?;
        let base = path.input.map(|input| input + 1).unwrap_or(1);
        let ceiling = path.output.unwrap_or(preset.slots.len());

        for (i, block) in blocks.iter().enumerate() {
            let position = (base + i) as i64;
            if base + i >= ceiling {
                return Err(format!(
                    "this tone has {} blocks; this device fits {i}",
                    blocks.len()
                ));
            }
            // A refusal here is usually pacing, not a verdict - the device is
            // still committing the previous edit. Ask quietly, settle, and
            // only a second refusal counts.
            let model = block.model;
            let placed = self.quietly(|d| d.set_model(position, model)) || {
                let _ = self.read_settled();
                self.run_on_device(|d| d.set_model(position, model))
            };
            if !placed {
                return Err(format!(
                    "this tone has {} blocks; this device took {i}",
                    blocks.len()
                ));
            }
            for (index, value, kind) in &block.params {
                let wire = kind.wire(*value);
                // A parameter the device declines is a detail; the block is
                // already right, so keep going rather than tearing down.
                let (index, wire) = (*index, wire.clone());
                if !self.quietly(|d| d.set_param(position, index, wire.clone())) {
                    let _ = self.read_settled();
                    let _ = self.quietly(|d| d.set_param(position, index, wire));
                }
            }
            if !block.enabled && !self.quietly(|d| d.set_enabled(position, false)) {
                let _ = self.read_settled();
                let _ = self.quietly(|d| d.set_enabled(position, false));
            }
        }
        Ok(())
    }

    /// Ask the device without reporting a complete refusal: for requests that
    /// will be retried, where the first no is pacing rather than an answer.
    /// Transport loss is still reported and drops the session before a retry.
    fn quietly<T>(&mut self, f: impl FnOnce(&mut hx_usb::Session) -> hx_usb::Result<T>) -> bool {
        self.try_optional_on_device(f).is_some()
    }

    /// Write a whole preset document over the loaded one.
    ///
    /// The bytes are parsed first. A malformed document is accepted by the
    /// device and then reads back as an empty preset, so refusing early is the
    /// difference between "that file is not a preset" and a wiped slot.
    /// Read the whole setlist off the pedal, document by document.
    ///
    /// This is the read half of a backup without writing a bundle: the same
    /// `read_preset_at` that made reading all 126 take under two seconds
    /// instead of two minutes, because it never loads a preset to read it.
    /// Nothing here writes to the device.
    fn capture_setlist(&mut self) {
        let setlist = self.setlist;
        let Some(names) = self.try_on_device(|d| d.presets(setlist)) else {
            return;
        };
        let total = names.len();
        let mut slots = Vec::with_capacity(total);
        for (index, name) in names.into_iter().enumerate() {
            self.send(Evt::Working {
                what: "reading the setlist".into(),
                progress: index as f32 / total.max(1) as f32,
            });
            // `Ok(None)` is a genuinely empty slot. An outer `None` means the
            // request itself failed; flattening the two would turn an
            // unreadable occupied slot into an empty one in the export.
            let Some(preset) = self.try_on_device(|d| d.read_preset_at(setlist, index as i64))
            else {
                self.send(Evt::Working {
                    what: String::new(),
                    progress: 1.0,
                });
                return;
            };
            let bytes = preset.map(|preset| preset.encode());
            slots.push((name, bytes));
        }
        self.send(Evt::Working {
            what: String::new(),
            progress: 1.0,
        });
        self.send(Evt::CapturedSetlist(slots));
    }

    /// Write a whole setlist onto the pedal.
    ///
    /// Every slot is a flash write, and unpaced flash writes are what once
    /// corrupted a setlist past a power cycle - so this goes through
    /// `write_preset_at` and `clear_preset_at`, which pace their own commits,
    /// one slot at a time and never in a hurry.
    fn push_setlist(&mut self, slots: Vec<SlotWrite>, name: Option<String>) {
        let why = match name {
            Some(name) => Why::Setlist { name },
            None => Why::Slots {
                slots: slots
                    .iter()
                    .filter_map(|(index, _)| usize::try_from(*index).ok())
                    .collect(),
            },
        };
        let setlist = self.setlist;
        let total = slots.len();
        let mut written = 0usize;
        for (step, (index, bytes)) in slots.into_iter().enumerate() {
            self.send(Evt::Working {
                what: "writing the setlist".into(),
                progress: step as f32 / total.max(1) as f32,
            });
            let ok = match bytes {
                Some((name, bytes)) => match hx_proto::Preset::parse(&bytes) {
                    Some(preset) => {
                        self.run_on_device(|d| d.write_preset_at(setlist, index, &name, &preset))
                    }
                    None => {
                        self.send(Evt::Failed(format!(
                            "{} is not a preset document",
                            self.slot_label(index)
                        )));
                        false
                    }
                },
                None => self.run_on_device(|d| d.clear_preset_at(setlist, index)),
            };
            if !ok {
                // The device has stopped answering; carrying on would be 100
                // more failures and a longer wait for the same news.
                break;
            }
            written += 1;
        }
        self.send(Evt::Working {
            what: String::new(),
            progress: 1.0,
        });
        if let Some(names) = self.try_on_device(|d| d.presets(setlist)) {
            self.send(Evt::Presets(names));
        }
        self.reload();
        self.send(Evt::Activity(format!(
            "wrote {written} presets to the pedal"
        )));
        // The bundle now describes a pedal that no longer exists. Re-reading it
        // whole costs a couple of seconds against the minutes of flash writes
        // that just happened, and the snapshot it rotates aside is the pedal as
        // it was before the setlist landed, which is worth having.
        self.refresh_automatic(&why);
    }

    /// Bring the automatic backup back in step with the pedal, if there is
    /// one, setting the copy it replaces aside with why.
    fn refresh_automatic(&mut self, why: &Why) {
        let Some(dir) = self.automatic.clone() else {
            return;
        };
        if hx_usb::backup::exists(&dir) {
            self.back_up(&dir, why, None);
        }
    }

    /// Returns whether the document landed.
    fn paste(&mut self, blob: &[u8]) -> bool {
        let Some(preset) = hx_proto::Preset::parse(blob) else {
            self.send(Evt::Failed("that is not a preset file".into()));
            return false;
        };
        // A paste replaces the whole document; it is exactly the kind of edit
        // someone reaches for undo after.
        let recorded = self.record_history();
        if self.run_on_device(|d| d.write_preset(&preset)) {
            self.dirty = true;
            self.present(&preset);
            return true;
        }
        if recorded {
            self.history.pop();
            self.report_history();
        }
        false
    }

    /// Read the preset back from the device and show it.
    /// The backup a connection takes. A bundle of this pedal taken today
    /// that still names what it holds is kept as it is: every save since
    /// refreshed its own preset in it. Otherwise the pedal is read, IRs it
    /// already holds copied rather than read again, until `skip` says stop.
    fn back_up_on_connect(&mut self, dir: &std::path::Path, skip: &std::sync::atomic::AtomicBool) {
        if let Some(since) = start_of_today() {
            let current = self.try_on_device(|d| hx_usb::backup::still_current(d, dir, since));
            if current == Some(true) {
                if let Ok(manifest) = hx_usb::backup::open(dir) {
                    self.send(Evt::BackupCurrent {
                        captured: manifest.captured,
                    });
                    return;
                }
            }
            if self.device.is_none() {
                return;
            }
        }
        self.back_up(dir, &Why::Connected, Some(skip));
    }

    /// Read the whole pedal into a bundle directory, stopping when `skip` is
    /// raised.
    fn back_up(
        &mut self,
        dir: &std::path::Path,
        why: &Why,
        skip: Option<&std::sync::atomic::AtomicBool>,
    ) {
        let stamp = now();
        // Put the copy that is there aside before overwriting it. Corruption is
        // noticed later than it happens, and a single bundle that every
        // connection refreshes is always the pedal as it is now - which is no
        // use at all when what you need is the pedal as it was on Tuesday.
        let mut set_aside = None;
        if Some(dir) == self.automatic.as_deref() {
            match hx_usb::backup::snapshot(dir, &datestamp(), KEEP_SNAPSHOTS) {
                // Why it was set aside goes with it, for the Backups history;
                // a copy without the note restores all the same.
                Ok(Some(copy)) => {
                    if let Err(e) = crate::backups::note_why(&copy, why) {
                        self.send(Evt::Activity(format!(
                            "could not note why a copy was kept: {e}"
                        )));
                    }
                    set_aside = Some(copy);
                }
                Ok(None) => {}
                Err(e) => self.send(Evt::Activity(format!("could not keep a snapshot: {e}"))),
            }
        }
        let events = self.events.clone();
        let options = hx_usb::backup::Capture {
            reuse_irs: true,
            cancelled: skip,
        };
        let outcome = self.try_on_device(|d| {
            hx_usb::backup::capture_with(d, dir, stamp, options, |step| {
                if let Some(evt) = working(&step) {
                    events.send(evt);
                }
            })
        });
        if outcome.is_none()
            && skip.is_some_and(|skip| skip.load(std::sync::atomic::Ordering::Relaxed))
            && self.device.is_some()
        {
            // The bundle is as it was, so the copy set aside from it is a
            // second copy of the same thing.
            if let Some(copy) = set_aside {
                let _ = std::fs::remove_dir_all(copy);
            }
            self.send(Evt::BackupSkipped {
                captured: hx_usb::backup::open(dir).ok().map(|m| m.captured),
            });
            return;
        }
        if let Some(manifest) = outcome {
            self.send(Evt::BackedUp {
                dir: dir.to_owned(),
                presets: manifest.presets.iter().filter(|n| !n.is_empty()).count(),
                settings: manifest.globals,
                irs: manifest.irs.len(),
                unreadable: hx_usb::backup::unreadable(dir).len(),
            });
        }
    }

    /// Write a bundle back onto the pedal, then show what is there now.
    fn restore_all(&mut self, dir: &std::path::Path) {
        let events = self.events.clone();
        let done = self.run_on_device(|d| {
            hx_usb::backup::restore(dir, d, hx_usb::backup::Parts::default(), |step| {
                if let Some(evt) = working(&step) {
                    events.send(evt);
                }
            })
        });
        if done {
            self.send(Evt::Activity("restored from backup".into()));
            self.refresh_automatic(&Why::Restore);
            let setlist = self.setlist;
            if let Some(names) = self.try_on_device(|d| d.presets(setlist)) {
                self.send(Evt::Presets(names));
            }
            self.reload();
        }
    }

    /// Keep the automatic backup current after a save.
    ///
    /// Silent on purpose: it costs milliseconds and nobody asked for it, so it
    /// should not interrupt. A missing backup directory simply means automatic
    /// backups are not set up yet, which is not an error worth reporting.
    fn back_up_one(&mut self, setlist: i64, index: i64) {
        let Some(dir) = self.automatic.clone() else {
            return;
        };
        if !hx_usb::backup::exists(&dir) {
            return;
        }
        let _ = self.try_on_device(|d| hx_usb::backup::capture_one_in(d, &dir, setlist, index));
    }

    fn reload(&mut self) {
        let Some(preset) = self.read_settled() else {
            return;
        };
        let Some(info) = self.try_on_device(|device| device.preset_info()) else {
            return;
        };
        self.adopt(info);
        self.present(&preset);
    }

    /// Take the device's word for which preset is loaded.
    ///
    /// When it is not the preset on screen, the edit buffer belongs to
    /// another preset now, and so does nothing recorded against the old one:
    /// its undo history would write the old preset over the new one's buffer,
    /// its unsaved flag would offer to save one into the other's slot, and an
    /// audition would restore a buffer the pedal has already thrown away. A
    /// switch of our own has dropped them already; this catches the ones the
    /// pedal made by itself, whenever a read first notices.
    fn adopt(&mut self, (setlist, index, name): (i64, i64, String)) {
        if (setlist, index) != (self.shown.setlist, self.shown.index) {
            self.forget_audition();
            self.trial = None;
            self.forget_history();
            self.dirty = false;
        }
        self.shown.setlist = setlist;
        self.shown.index = index;
        self.shown.name = name;
    }

    /// Read the preset, giving the device time to settle first if it must.
    ///
    /// A document write takes the device a moment to commit, and a read that
    /// lands inside that moment fails. That is a busy device, not a dead one:
    /// only when it stays unreachable is the session dropped.
    fn read_settled(&mut self) -> Option<hx_proto::Preset> {
        let mut last = None;
        for attempt in 0..3 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(300));
            }
            let result = self.device.as_mut()?.read_preset();
            match result {
                Ok(preset) => return Some(preset),
                Err(error) if !error.loses_session() => last = Some(error),
                Err(error) => {
                    self.send(Evt::Failed(error.to_string()));
                    self.let_go();
                    return None;
                }
            }
        }
        if let Some(e) = last {
            self.send(Evt::Failed(e.to_string()));
        }
        self.let_go();
        None
    }

    /// Show a preset document the worker already holds.
    ///
    /// Every edit used to be followed by a read-back, and the device commits
    /// writes slowly enough that the read could return the *old* document -
    /// a drag that "didn't take" - or fail outright and drop the session.
    /// For our own writes the written bytes are the truth, so the view is
    /// built from them and the wire stays quiet.
    fn present(&mut self, preset: &hx_proto::Preset) {
        let firmware = preset.firmware().unwrap_or_default();
        // Everything the signal passes through, not just the effects: HX Edit
        // draws the input, output and any split/join, and a chain without them
        // reads as though it starts nowhere.
        let chain = chain_of(preset);
        self.snapshot_taken = false;
        self.shown.snapshot = active_snapshot(preset);
        self.send_setlist();
        self.send(Evt::Loaded {
            index: self.shown.index,
            name: self.shown.name.clone(),
            firmware,
            tempo: preset.tempo(),
            snapshots: preset.snapshots(),
            snapshot: self.shown.snapshot,
            snapshot_details: preset.snapshot_details(),
            chain,
            layout: preset.layout(),
            assignments: preset.assignments(
                self.device
                    .as_ref()
                    .map_or(hx_proto::rpc::ControlLayout::Stomp, |d| d.profile.controls),
            ),
            dirty: self.dirty,
        });
    }

    fn poll(&mut self) {
        let mut look = std::mem::take(&mut self.recheck);
        let Some(device) = self.device.as_mut() else {
            return;
        };
        let polled = device.poll_notifications();
        let mut snapshot = None;
        // What was turned or switched at the pedal: before the last preset
        // load it announced, and since.
        let mut earlier = Vec::new();
        let mut turned = Vec::new();
        if let Ok(events) = &polled {
            for (event, args) in events {
                let line = format!("event {event}: {args:?}");
                self.events.send(Evt::Activity(line));
                // A snapshot being recalled announces the bypasses it
                // changes between these two; they are its state, not edits.
                match *event {
                    SNAPSHOT_RECALLING => self.recalling = Some(Instant::now()),
                    SNAPSHOT_RECALLED => self.recalling = None,
                    _ => {}
                }
                match notice(*event, args) {
                    Notice::Preset => {
                        look = true;
                        earlier.append(&mut turned);
                    }
                    Notice::Unknown => look = true,
                    Notice::Snapshot(index) => snapshot = Some(index),
                    Notice::Enabled { block, enabled } => {
                        let recalling = self
                            .recalling
                            .is_some_and(|since| since.elapsed() < Self::RECALL);
                        if !recalling {
                            turned.push((
                                (block, None),
                                f32::from(u8::from(enabled)),
                                Evt::PedalEnabled { block, enabled },
                            ));
                        }
                    }
                    Notice::Param {
                        block,
                        index,
                        value,
                    } => turned.push((
                        (block, i64::try_from(index).ok()),
                        value,
                        Evt::PedalParam {
                            block,
                            index,
                            value,
                        },
                    )),
                    Notice::Chatter => {}
                }
            }
        }
        // An idle read timeout is already represented as `Ok(None)`. Anything
        // that reaches this error arm is transport or protocol loss, and the
        // next poll cannot safely reuse the session's sequence state.
        if let Err(e) = polled.map(|_| ()).and_then(|_| device.keepalive()) {
            self.send(Evt::Failed(e.to_string()));
            return self.let_go();
        }
        let reloaded = look && self.follow_preset();
        if !reloaded {
            // No other preset after all: what came before the announcement
            // belongs to this one too.
            earlier.append(&mut turned);
            turned = earlier;
        }
        // After a reload only what followed the load is shown. The document
        // just read holds those values already, but it arrived as a preset
        // with nothing to save, and it has something now.
        self.show_pedal_edits(turned);
        if !reloaded && snapshot.is_some_and(|index| self.shown.snapshot != Some(index)) {
            // Another snapshot is the same preset in another state: the
            // chain is read again, and the history and unsaved changes stay.
            self.reload();
        }
    }

    /// Show what was turned or switched at the pedal itself.
    ///
    /// The editor used to drop these as the echo of its own edits, which
    /// they usually are, so a stomp or a knob at the pedal left the screen
    /// showing what was no longer true. An announcement of a value the
    /// editor wrote to that control within [`Self::ECHO`] is still dropped:
    /// mid-drag the echo of an earlier step would otherwise pull the control
    /// back. Any other value changed the edit buffer without us, so the
    /// preset has changes to save.
    fn show_pedal_edits(&mut self, turned: Vec<(Control, f32, Evt)>) {
        self.written.retain(|_, values| {
            values.retain(|(_, at)| at.elapsed() < Self::ECHO);
            !values.is_empty()
        });
        for (what, value, evt) in turned {
            let echo = self
                .written
                .get(&what)
                .is_some_and(|values| values.iter().any(|(wrote, _)| same_value(*wrote, value)));
            if echo {
                continue;
            }
            self.dirty = true;
            self.send(evt);
        }
    }

    /// Remember a value the editor is about to write, to know its echo.
    fn wrote(&mut self, what: Control, value: f32) {
        self.written
            .entry(what)
            .or_default()
            .push((value, Instant::now()));
    }

    /// How long after one of the editor's own writes an announcement of the
    /// same value is taken for its echo. Echoes arrive within a poll or two.
    const ECHO: Duration = Duration::from_millis(1500);

    /// How long a snapshot recall may go unfinished before the bypasses the
    /// pedal announces count as edits again. A recall is over within one
    /// poll; this only keeps a lost ending from hiding stomps for good.
    const RECALL: Duration = Duration::from_secs(2);

    /// Catch up with a preset the pedal loaded by itself.
    ///
    /// The pedal announces a switch from its own footswitches the way it
    /// announces one of ours, so the announcement cannot say whose it was.
    /// The device's answer to which preset is loaded can: anything but the
    /// one on screen is reloaded, and `adopt` lets go of what belonged to the
    /// old one. Before this, the editor kept showing the old preset, and undo,
    /// Save and every knob acted on the new one with the old one's state.
    /// Returns whether it reloaded.
    fn follow_preset(&mut self) -> bool {
        // Asked quietly: a pedal in the middle of a load may refuse, which is
        // patience rather than news, so it is asked again next time.
        let Some((setlist, index, name)) = self.try_optional_on_device(|d| d.preset_info()) else {
            self.recheck = self.device.is_some();
            return false;
        };
        if (setlist, index) == (self.shown.setlist, self.shown.index) {
            return false;
        }
        let label = self.slot_label(index);
        self.send(Evt::Activity(format!("the pedal loaded {label} {name}")));
        // A list showing the setlist the pedal was playing from follows it
        // to the one it plays from now; one being browsed stays put.
        let follow = self.setlist == self.shown.setlist && setlist != self.setlist;
        self.reload();
        if follow {
            self.show_setlist(setlist);
        }
        true
    }

    /// Run something on the device, reporting failure. Returns whether it worked.
    fn run_on_device(
        &mut self,
        f: impl FnOnce(&mut hx_usb::Session) -> hx_usb::Result<()>,
    ) -> bool {
        self.try_on_device(f).is_some()
    }

    fn try_on_device<T>(
        &mut self,
        f: impl FnOnce(&mut hx_usb::Session) -> hx_usb::Result<T>,
    ) -> Option<T> {
        let (result, untouched) = {
            let device = self.device.as_mut()?;
            let before = device.channel_stats();
            let result = f(device);
            (result, device.channel_stats() == before)
        };
        match result {
            Ok(value) => Some(value),
            // Asked for: the caller says what became of the work.
            Err(hx_usb::Error::Cancelled) => None,
            Err(e) => {
                let lost = loses_session(&e, untouched);
                self.events.send(Evt::Failed(e.to_string()));
                if lost {
                    // Never let the next queued click write onto an unknown
                    // transaction/sequence state. Releasing the interface is
                    // the only safe response; the UI can offer a fresh Connect
                    // after the pedal itself is healthy again.
                    self.let_go();
                }
                None
            }
        }
    }

    /// Probe an optional device capability quietly when the device explicitly
    /// refuses it, while still treating transport loss as session loss.
    fn try_optional_on_device<T>(
        &mut self,
        f: impl FnOnce(&mut hx_usb::Session) -> hx_usb::Result<T>,
    ) -> Option<T> {
        let (result, untouched) = {
            let device = self.device.as_mut()?;
            let before = device.channel_stats();
            let result = f(device);
            (result, device.channel_stats() == before)
        };
        match result {
            Ok(value) => Some(value),
            Err(hx_usb::Error::Device(_)) => None,
            Err(error) => {
                self.events.send(Evt::Failed(error.to_string()));
                if loses_session(&error, untouched) {
                    self.let_go();
                }
                None
            }
        }
    }

    fn send(&self, evt: Evt) {
        self.events.send(evt);
    }
}

/// A block's bypass, or one of its controls by index.
type Control = (i64, Option<i64>);

/// The events that open and close a snapshot recall
/// (docs/_reference/opcodes.md, section 3).
const SNAPSHOT_RECALLING: i64 = 42;
const SNAPSHOT_RECALLED: i64 = 46;

/// A parameter's wire value as the number a document holds for it.
fn native(value: &hx_proto::msgpack::Value) -> Option<f32> {
    match value {
        hx_proto::msgpack::Value::Bool(on) => Some(f32::from(u8::from(*on))),
        value => value.as_f32(),
    }
}

/// Whether an announced value is one the editor wrote, allowing for the
/// rounding of a float sent and sent back.
fn same_value(wrote: f32, announced: f32) -> bool {
    (wrote - announced).abs() <= 1e-4 * wrote.abs().max(1.0)
}

/// What a notification from the pedal means for the editor.
#[derive(Debug, PartialEq)]
enum Notice {
    /// A preset is loading or has loaded: from the front panel, or the echo
    /// of a switch the editor asked for.
    Preset,
    /// A snapshot was selected, by its zero-based index.
    Snapshot(usize),
    /// A block was switched on or off.
    Enabled { block: i64, enabled: bool },
    /// A control took a new value, in its native units.
    Param {
        block: i64,
        index: usize,
        value: f32,
    },
    /// Nothing to follow: completions, the steady tick, edits echoed back.
    Chatter,
    /// An event never seen in a capture, which could be any of the above.
    Unknown,
}

/// Read a notification by its id and arguments.
///
/// The ids are the ones every capture shows (docs/_reference/opcodes.md,
/// section 3). A preset load is announced as event 8 when it starts and 4
/// when it ends, each with the setlist and slot, and as event 22 reporting
/// object 28, the loaded slot. Selecting a snapshot announces events 42 and
/// 46 with its index under key 92 (`captures/05-snapshots.log`). Those were
/// all captured from switches HX Edit asked for; a footswitch has not been
/// captured, so an event that is not known to be chatter is treated as
/// possibly a switch, which costs one question to the device.
///
/// Since then an HX Stomp at 3.80 has been watched while its own controls
/// were used. A preset footswitch announces 8, 22 and 4 as above, a snapshot
/// 42 and 46. A stomp switch announces 41 for the press and the release and
/// 49 with the block and its new state; a turned knob announces 30 with the
/// block, the parameter index and the value, once per step.
fn notice(event: i64, args: &hx_proto::msgpack::Value) -> Notice {
    use hx_proto::msgpack::Value;
    use hx_proto::rpc::key;

    // State changes carry their own arguments one level down, under the
    // same key the notification used for its arguments.
    let inner = args.get(key::EVENT_ARGS).unwrap_or(args);
    let number = |k| inner.get(k).and_then(Value::as_i64);
    const LOADED_SLOT: i64 = 28;
    // Event 49 is three messages, told apart by key 121 beside the
    // arguments: 17 is a bypass (docs/_reference/opcodes.md, section 3).
    const METHOD: i64 = 121;
    const BYPASS: i64 = 17;
    let number_at = |k| args.get(k).and_then(Value::as_i64);
    match event {
        4 | 8 => Notice::Preset,
        22 if number(key::OBJECT_ID) == Some(LOADED_SLOT) => Notice::Preset,
        42 | 46 => match number(key::SNAPSHOT).and_then(|n| usize::try_from(n).ok()) {
            Some(index) => Notice::Snapshot(index),
            None => Notice::Unknown,
        },
        30 => {
            let value = inner.get(key::VALUE).and_then(native);
            let index = number(key::PARAM_INDEX).and_then(|n| usize::try_from(n).ok());
            match (number(key::BLOCK), index, value) {
                (Some(block), Some(index), Some(value)) => Notice::Param {
                    block,
                    index,
                    value,
                },
                _ => Notice::Chatter,
            }
        }
        49 if number_at(METHOD) == Some(BYPASS) => {
            match (
                number(key::BLOCK),
                inner.get(key::ENABLED).and_then(Value::as_bool),
            ) {
                (Some(block), Some(enabled)) => Notice::Enabled { block, enabled },
                _ => Notice::Chatter,
            }
        }
        1 | 6 | 20 | 21 | 22 | 23 | 31 | 33 | 34 | 37 | 39 | 41 | 49 | 56 | 59 | 60 => {
            Notice::Chatter
        }
        _ => Notice::Unknown,
    }
}

/// The snapshot a preset document has active.
///
/// Key 6 of the snapshot section: selecting the second, third and first
/// snapshot in turn read back as 1, 2 and 0 there (`captures/05-snapshots.log`).
fn active_snapshot(preset: &hx_proto::Preset) -> Option<usize> {
    const SNAPSHOT_SECTION: i64 = 10;
    const ACTIVE: i64 = 6;
    let index = preset
        .tone
        .get(SNAPSHOT_SECTION)?
        .get(ACTIVE)?
        .as_i64()
        .and_then(|n| usize::try_from(n).ok())?;
    (index < preset.snapshots().len()).then_some(index)
}

/// Whether a failed device call leaves the session unusable.
///
/// hx-usb reports a request it will not send - an argument out of range, a
/// document that does not encode, a file that is not a WAV - as a protocol
/// error, the same kind as a reply that makes no sense, and a protocol error
/// ends the session. A request that never left changed nothing, though: no
/// sequence number was spent and nothing arrived, so the conversation is
/// exactly where it was. Dropping the pedal for one out-of-range value turned
/// a dragged controller end into a disconnect. Only a protocol error with no
/// traffic behind it is forgiven; transport failures and timeouts still end
/// the session however little they sent.
fn loses_session(error: &hx_usb::Error, untouched: bool) -> bool {
    match error {
        hx_usb::Error::Protocol(_) if untouched => false,
        error => error.loses_session(),
    }
}

/// Seconds since the epoch, for stamping a bundle.
/// When today began here, in seconds since the epoch.
fn start_of_today() -> Option<u64> {
    let start = jiff::Zoned::now().start_of_day().ok()?;
    u64::try_from(start.timestamp().as_second()).ok()
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// How many dated copies of the pedal to keep behind the current one.
///
/// A whole pedal is a few megabytes, so this is tens of megabytes at worst -
/// against the alternative, which is having exactly one copy and it being the
/// broken one.
const KEEP_SNAPSHOTS: usize = 10;

/// The current date and time, as a name that sorts by time.
///
/// Most significant first and no separators that a filesystem would object to,
/// so ordering the snapshots by name orders them by age without trusting any
/// filesystem's idea of when a directory was written.
fn datestamp() -> String {
    stamp_of(now())
}

/// The date maths, apart from the clock so it can be checked.
///
/// Days from the Unix epoch converted with the civil-from-days algorithm, which
/// is exact and needs no calendar library for the one place this program has
/// ever needed a date.
pub(crate) fn stamp_of(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let time = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02} {:02}{:02}{:02}",
        time / 3_600,
        (time % 3_600) / 60,
        time % 60
    )
}

/// Where the automatic backup lives: one bundle, kept current.
pub fn automatic_dir() -> Option<std::path::PathBuf> {
    hx_catalog::home::backups().map(|d| d.join("automatic.hxbundle"))
}

/// Turn a capture or restore step into something to show.
fn working(step: &hx_usb::backup::Step) -> Option<Evt> {
    use hx_usb::backup::Step;
    Some(match step {
        Step::Presets { done, total, .. } => Evt::Working {
            what: "presets".into(),
            progress: *done as f32 / (*total).max(1) as f32,
        },
        Step::Globals => Evt::Working {
            what: "settings".into(),
            progress: 0.9,
        },
        Step::Irs { done, total } => Evt::Working {
            what: "impulse responses".into(),
            progress: 0.9 + 0.1 * (*done as f32 / (*total).max(1) as f32),
        },
        Step::Done => Evt::Working {
            what: String::new(),
            progress: 1.0,
        },
    })
}

/// A device setting as a plain number, whatever shape it arrived in: a switch
/// is 0 or 1, a choice its index, a number itself.
fn as_number(value: &hx_proto::msgpack::Value) -> Option<f32> {
    use hx_proto::msgpack::Value;
    Some(match value {
        Value::Bool(b) => *b as u8 as f32,
        Value::Int(i) | Value::WideInt(i, _) => *i as f32,
        Value::UInt(u) | Value::Wide(u, _) => *u as f32,
        Value::F32(f) => *f,
        Value::F64(f) => *f as f32,
        _ => return None,
    })
}

/// Put an edited setting back into the exact scalar shape the device supplied.
fn shape_setting_value(
    current: &hx_proto::msgpack::Value,
    value: f32,
) -> Option<hx_proto::msgpack::Value> {
    use hx_proto::msgpack::Value;

    if !value.is_finite() {
        return None;
    }
    Some(match current {
        Value::Bool(_) => Value::Bool(value >= 0.5),
        Value::Int(_) => Value::Int(value.round() as i64),
        Value::UInt(_) => Value::UInt((value >= 0.0).then(|| value.round() as u64)?),
        Value::Wide(_, width) => Value::Wide((value >= 0.0).then(|| value.round() as u64)?, *width),
        Value::WideInt(_, width) => Value::WideInt(value.round() as i64, *width),
        Value::F32(_) => Value::F32(value),
        Value::F64(_) => Value::F64(f64::from(value)),
        _ => return None,
    })
}

/// Whether a command leaves the loaded preset or writes the pedal's memory,
/// so an audition is put back before it runs. Everything else (an edit, a
/// snapshot, an undo, a look at the pedal's libraries) happens to the tone
/// being auditioned and stays with it.
fn ends_audition(cmd: &Cmd) -> bool {
    matches!(
        cmd,
        Cmd::Connect
            | Cmd::Disconnect
            | Cmd::Quit
            | Cmd::BackUp(_)
            | Cmd::BackUpOnConnect { .. }
            | Cmd::RestoreAll(_)
            | Cmd::Rename { .. }
            | Cmd::RenameLoaded(_)
            | Cmd::SelectPreset(_)
            | Cmd::Switch { .. }
            | Cmd::SelectSetlist(_)
            | Cmd::LoadDocument { .. }
            | Cmd::LoadSteps { .. }
            | Cmd::SavePreset
            | Cmd::PastePreset(_)
            | Cmd::ClearPreset(_)
            | Cmd::CaptureSetlist
            | Cmd::PushSetlist(_)
            | Cmd::WriteSetlist { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use hx_proto::frame::{ChannelHeader, FLAG_HANDSHAKE, MSG_ACK, MSG_DATA};
    use hx_proto::msgpack::{Encoder, Value};
    use hx_proto::rpc::{key, op, Message, StreamReader};
    use hx_proto::{ChannelId, Frame};
    use std::collections::{BTreeMap, VecDeque};
    use std::sync::Mutex;

    /// A line of activity, which every notification from the pedal sends,
    /// chatter included, wakes the UI only while the activity view shows
    /// it. Everything else the worker sends wakes it at once.
    #[test]
    fn only_shown_activity_and_real_events_wake_the_ui() {
        let chatter = Evt::Activity("event 22: [120.0]".into());
        assert!(!wakes(&chatter, false));
        assert!(wakes(&chatter, true));
        for evt in [Evt::Disconnected, Evt::Presets(vec!["Glass Clean".into()])] {
            assert!(wakes(&evt, false));
            assert!(wakes(&evt, true));
        }

        let ctx = egui::Context::default();
        let signal = RepaintSignal::default();
        assert!(!signal.wanted(&chatter), "nothing to wake before binding");
        signal.bind(&ctx);
        assert!(!signal.wanted(&chatter), "the view starts closed");
        set_activity_shown(&ctx, true);
        assert!(signal.wanted(&chatter));
        set_activity_shown(&ctx, false);
        assert!(!signal.wanted(&chatter));
        assert!(signal.wanted(&Evt::Disconnected));
    }

    /// A worker's activity sent while nobody looks still reaches the log.
    #[test]
    fn unshown_activity_still_arrives() {
        let (tx, rx) = mpsc::channel();
        let ctx = egui::Context::default();
        let repaint = RepaintSignal::default();
        repaint.bind(&ctx);
        let events = Events { tx, repaint };
        events.send(Evt::Activity("event 20".into()));
        assert!(matches!(rx.try_recv(), Ok(Evt::Activity(line)) if line == "event 20"));
    }

    /// The snapshot names are the only dates this program writes, and they are
    /// what a person reads when choosing which copy of their pedal to go back
    /// to. Civil-from-days is easy to get subtly wrong, so it is pinned at the
    /// points where it usually breaks: an epoch, a leap day, and a century that
    /// is not a leap year.
    #[test]
    fn the_datestamp_is_a_real_date_that_sorts_by_time() {
        assert_eq!(stamp_of(0), "1970-01-01 000000");
        assert_eq!(stamp_of(86_399), "1970-01-01 235959");
        assert_eq!(stamp_of(86_400), "1970-01-02 000000");
        // 2000 was a leap year; 1900 was not, and 2100 will not be.
        assert_eq!(stamp_of(951_782_400), "2000-02-29 000000");
        assert_eq!(stamp_of(4_107_542_400), "2100-03-01 000000");
        // The date this was written.
        assert_eq!(stamp_of(1_786_060_800), "2026-08-07 000000");

        // Sorting the names sorts them by time, which is what prunes the
        // oldest snapshot rather than an arbitrary one.
        let mut names = [stamp_of(1_786_060_800), stamp_of(0), stamp_of(951_782_400)];
        names.sort();
        assert_eq!(names[0], stamp_of(0));
        assert_eq!(names[2], stamp_of(1_786_060_800));
    }

    #[test]
    fn setting_edits_preserve_the_device_wire_type() {
        use hx_proto::msgpack::Value;

        let cases = [
            (Value::Bool(false), Value::Bool(true)),
            (Value::Int(0), Value::Int(2)),
            (Value::UInt(0), Value::UInt(2)),
            (Value::Wide(0, 4), Value::Wide(2, 4)),
            (Value::WideInt(0, 2), Value::WideInt(2, 2)),
            (Value::F32(0.0), Value::F32(1.5)),
            (Value::F64(0.0), Value::F64(1.5)),
        ];
        for (current, expected) in cases {
            assert_eq!(shape_setting_value(&current, 1.5), Some(expected));
        }

        assert!(shape_setting_value(&Value::UInt(0), -1.0).is_none());
        assert!(shape_setting_value(&Value::Str("old".into()), 1.0).is_none());
        assert!(shape_setting_value(&Value::F32(0.0), f32::NAN).is_none());
    }

    /// A pedal on the far side of the byte transport.
    ///
    /// Enough of the channel protocol to carry requests in, and answers and
    /// notifications out, in front of one edit buffer and a few stored
    /// presets, so the worker can be driven end to end with no hardware. It
    /// answers every request at once and keeps every one it was sent, which
    /// is how a test says what did, and did not, reach the pedal.
    struct Pedal {
        /// The loaded preset: setlist, slot and name.
        loaded: (i64, i64, String),
        /// The edit buffer, as a document.
        buffer: Vec<u8>,
        /// What each slot holds: its name and its document.
        stored: BTreeMap<i64, (String, Vec<u8>)>,
        /// Opcodes refused, with the error code each refusal carries.
        refuse: BTreeMap<i64, i64>,
        /// Whether the cable is out: every transfer fails.
        unplugged: bool,
        /// Impulse responses, as (slot, name).
        irs: Vec<(i64, String)>,
        /// Every request that arrived, as (opcode, arguments).
        requests: Vec<(i64, Value)>,
        /// Transfers waiting for the host to read them.
        outbox: VecDeque<Vec<u8>>,
        /// Stream bytes from the host that are not yet a whole message.
        inbox: BTreeMap<u16, StreamReader>,
        /// Stream bytes taken on each channel since it was opened: what the
        /// pedal's acknowledgements count, and how a send knows it has room.
        taken: BTreeMap<u16, u32>,
        /// The next sequence number on each channel.
        seq: BTreeMap<u16, u16>,
    }

    /// The test preset with its tempo changed, so two slots hold documents
    /// that can be told apart.
    fn document(tempo: f32) -> Vec<u8> {
        let mut preset =
            hx_proto::Preset::parse(include_bytes!("../../hx-proto/tests/preset.bin")).unwrap();
        assert!(preset.set_tempo(tempo));
        preset.encode()
    }

    /// A document with another snapshot active, the way the pedal's own
    /// buffer reads after one is picked.
    fn with_snapshot(document: &[u8], index: i64) -> Vec<u8> {
        let mut preset = hx_proto::Preset::parse(document).unwrap();
        let active = preset
            .tone
            .get_mut(10)
            .and_then(|section| section.get_mut(6))
            .expect("the snapshot section names the active one");
        *active = Value::Int(index);
        preset.encode()
    }

    /// A state-change notification's arguments as the captures show them:
    /// three tags, and the arguments themselves one level down.
    fn state_change(tags: [i64; 3], args: Value) -> Value {
        hx_proto::msgmap! {
            82 => Value::Int(tags[0]),
            68 => Value::Int(tags[1]),
            121 => Value::Int(tags[2]),
            key::EVENT_ARGS => args,
        }
    }

    impl Pedal {
        /// Slot 2, "Clean", is loaded; slot 5, "Lead", is stored beside it.
        fn new() -> Arc<Mutex<Pedal>> {
            let clean = document(120.0);
            let stored = BTreeMap::from([
                (2, ("Clean".to_owned(), clean.clone())),
                (5, ("Lead".to_owned(), document(90.0))),
            ]);
            Arc::new(Mutex::new(Pedal {
                loaded: (0, 2, "Clean".to_owned()),
                buffer: clean,
                stored,
                refuse: BTreeMap::new(),
                unplugged: false,
                irs: Vec::new(),
                requests: Vec::new(),
                outbox: VecDeque::new(),
                inbox: BTreeMap::new(),
                taken: BTreeMap::new(),
                seq: BTreeMap::new(),
            }))
        }

        fn opcodes(&self) -> Vec<i64> {
            self.requests.iter().map(|(opcode, _)| *opcode).collect()
        }

        /// Say something unasked, on the events channel.
        fn notify(&mut self, event: i64, args: Value) {
            self.reply(
                ChannelId::EVENTS.device,
                &Message::Notification { event, args },
            );
        }

        /// Load a stored preset with nobody asking, as a footswitch does,
        /// and say nothing about it.
        fn switch_quietly(&mut self, index: i64) {
            let (name, document) = self.stored[&index].clone();
            self.loaded = (0, index, name);
            self.buffer = document;
        }

        /// Announce a load the way every captured one is: event 8 as it
        /// starts and event 4 as it ends, each naming the slot.
        fn announce_load(&mut self, index: i64) {
            for (event, step) in [(8, 5), (4, 6)] {
                let slot = hx_proto::msgmap! {
                    key::SETLIST => Value::Int(0),
                    key::PRESET_INDEX => Value::Int(index),
                };
                self.notify(event, state_change([1, 1, step], slot));
            }
        }

        /// A footswitch: the pedal loads the preset and says so.
        fn switch_to(&mut self, index: i64) {
            self.switch_quietly(index);
            self.announce_load(index);
        }

        /// Send the last `count` messages in one transfer, the way the
        /// device coalesces frames when it has several to say.
        fn coalesce(&mut self, count: usize) {
            let split = self.outbox.len() - count;
            let frames: Vec<u8> = self.outbox.drain(split..).flatten().collect();
            self.outbox.push_back(frames);
        }

        fn receive(&mut self, bytes: &[u8]) {
            let Ok(frame) = Frame::decode(bytes) else {
                return;
            };
            let Some((header, rest)) = ChannelHeader::decode(&frame.payload) else {
                return;
            };
            if frame.flags == FLAG_HANDSHAKE {
                self.taken.insert(frame.dst, 0);
            }
            if !header.has_data() || rest.is_empty() {
                return;
            }
            let node = frame.dst;
            let taken = self.taken.entry(node).or_insert(0);
            *taken = taken.wrapping_add(rest.len() as u32);
            let reader = self.inbox.entry(node).or_default();
            reader.push(rest);
            let messages = reader.take_messages().unwrap_or_default();
            if messages.is_empty() {
                // Part of a message: acknowledged on its own, which is what
                // lets the rest of it be sent.
                self.send(node, MSG_ACK, &[]);
            }
            for message in messages {
                if let Ok(Message::Request { txn, opcode, args }) =
                    Message::try_from_value(message.body)
                {
                    self.requests.push((opcode, args.clone()));
                    let (status, result) = self.answer(opcode, &args);
                    self.reply(
                        node,
                        &Message::Response {
                            txn,
                            status,
                            result,
                        },
                    );
                }
            }
        }

        fn answer(&mut self, opcode: i64, args: &Value) -> (i64, Value) {
            if let Some(code) = self.refuse.get(&opcode) {
                return (
                    255,
                    hx_proto::msgmap! { key::ERROR_CODE => Value::Int(*code) },
                );
            }
            let number = |k| args.get(k).and_then(Value::as_i64).unwrap_or_default();
            match opcode {
                op::PRESET_INFO => {
                    let (setlist, index, name) = self.loaded.clone();
                    let info = hx_proto::msgmap! {
                        key::SETLIST => Value::Int(setlist),
                        key::PRESET_INDEX => Value::Int(index),
                        key::NAME => Value::Str(name),
                    };
                    (0, info)
                }
                op::READ_PRESET => (0, Value::Bin(self.buffer.clone(), 2)),
                op::LIST_PRESETS => {
                    let last = self.stored.keys().max().copied().unwrap_or_default();
                    let names = (0..=last)
                        .map(|index| {
                            let name = self.stored.get(&index).map(|(name, _)| name.clone());
                            hx_proto::msgmap! {
                                index => hx_proto::msgmap! {
                                    key::NAME => Value::Str(name.unwrap_or_default()),
                                },
                            }
                        })
                        .collect();
                    (0, Value::Array(names))
                }
                op::LIST_SETLISTS => (
                    0,
                    Value::Array(vec![hx_proto::msgmap! {
                        0 => Value::Str("PRESETS".into()),
                    }]),
                ),
                op::LIST_IRS if self.irs.is_empty() => (0, Value::Nil),
                op::LIST_IRS => {
                    let listed = self
                        .irs
                        .iter()
                        .map(|(slot, name)| {
                            hx_proto::msgmap! {
                                key::IR_SLOT => Value::Int(*slot),
                                key::NAME => Value::Str(name.clone()),
                            }
                        })
                        .collect();
                    (0, Value::Array(listed))
                }
                op::UPLOAD_IR => {
                    let name = args.get(key::NAME).and_then(Value::as_str);
                    let uploaded = (number(key::IR_SLOT), name.unwrap_or_default().to_owned());
                    self.irs.retain(|(slot, _)| *slot != uploaded.0);
                    self.irs.push(uploaded);
                    (0, Value::Nil)
                }
                op::FETCH_OBJECT => {
                    let object = hx_proto::msgmap! {
                        key::OBJECT_ID => Value::Int(number(key::OBJECT_ID)),
                        key::VALUE => Value::Bool(false),
                    };
                    (0, object)
                }
                op::SELECT_PRESET => {
                    let index = number(key::PRESET_INDEX);
                    let Some((name, document)) = self.stored.get(&index).cloned() else {
                        return (255, hx_proto::msgmap! { key::ERROR_CODE => Value::Int(-3) });
                    };
                    self.loaded = (number(key::SETLIST), index, name);
                    self.buffer = document;
                    (0, Value::Nil)
                }
                op::WRITE_PRESET => {
                    if let Some(document) = args.get(key::DOCUMENT).and_then(Value::as_raw) {
                        self.buffer = document.to_vec();
                    }
                    (0, Value::Nil)
                }
                op::SAVE_PRESET => {
                    let name = args
                        .get(key::NAME)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let saved = (name, self.buffer.clone());
                    self.stored.insert(number(key::PRESET_INDEX), saved);
                    (0, Value::Nil)
                }
                _ => (0, Value::Nil),
            }
        }

        /// Queue one message for the host, on the channel `node` names.
        fn reply(&mut self, node: u16, message: &Message) {
            let body = Encoder::encode(&message.to_value());
            // From the device, on a service nothing reads, and its length.
            let mut stream = vec![0; 4];
            stream.extend_from_slice(&(body.len() as u32).to_le_bytes());
            stream.extend_from_slice(&body);
            self.send(node, MSG_DATA, &stream);
        }

        /// Queue one frame for the host. Its acknowledgement is what an HX
        /// Stomp sends: the stream bytes taken on the channel plus 0x200.
        fn send(&mut self, node: u16, msg_type: u16, stream: &[u8]) {
            let ack = 0x200u32.wrapping_add(self.taken.get(&node).copied().unwrap_or(0));
            let seq = self.seq.entry(node).or_insert(0);
            let mut payload = Vec::new();
            ChannelHeader {
                seq: *seq,
                msg_type,
                ack,
            }
            .encode_into(&mut payload);
            *seq = seq.wrapping_add(1);
            payload.extend_from_slice(stream);
            let host = ChannelId::ALL
                .iter()
                .find(|channel| channel.device == node)
                .map_or(0, |channel| channel.host);
            self.outbox
                .push_back(Frame::new(host, node, payload).encode().unwrap());
        }
    }

    /// The USB cable, as far as the session can tell.
    struct Cable(Arc<Mutex<Pedal>>);

    impl Cable {
        /// The pedal, even after a failed assertion poisoned the lock: the
        /// session still drains it on the way down, and a second panic there
        /// would abort the run instead of reporting the first.
        fn pedal(&self) -> std::sync::MutexGuard<'_, Pedal> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        }
    }

    impl hx_usb::Wire for Cable {
        fn send(&mut self, bytes: &[u8]) -> hx_usb::Result<()> {
            let mut pedal = self.pedal();
            if pedal.unplugged {
                return Err(hx_usb::Error::Usb("the cable is out".into()));
            }
            pedal.receive(bytes);
            Ok(())
        }

        fn recv(&mut self, _timeout: Duration) -> hx_usb::Result<Vec<u8>> {
            let mut pedal = self.pedal();
            if pedal.unplugged {
                return Err(hx_usb::Error::Usb("the cable is out".into()));
            }
            pedal
                .outbox
                .pop_front()
                .ok_or_else(|| hx_usb::Error::Usb("read timed out".into()))
        }
    }

    /// A session with `pedal` on the other end of the cable.
    fn session(pedal: &Arc<Mutex<Pedal>>) -> hx_usb::Session {
        hx_usb::Session::replaying(Box::new(Cable(pedal.clone())), hx_proto::HX_STOMP)
            .expect("the pretend pedal answers")
    }

    /// A worker connected to `pedal`, showing what it has loaded, with
    /// nothing left to say about getting there.
    fn worker(pedal: &Arc<Mutex<Pedal>>) -> (Worker, Receiver<Evt>) {
        let (_commands, cmds) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        let mut worker = Worker::new(
            cmds,
            Events {
                tx,
                repaint: RepaintSignal::default(),
            },
            None,
        );
        worker.opened(session(pedal));
        let _ = events.try_iter().count();
        (worker, events)
    }

    fn scratch_bundle(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "tonepush-connect-backup-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root.join("automatic.hxbundle")
    }

    /// Skip ends the connection's backup with the pedal still connected and
    /// the last backup as it was; nothing is reported as having gone wrong.
    #[test]
    fn a_skipped_connection_backup_keeps_the_pedal_and_the_last_backup() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        let dir = scratch_bundle("skip");
        worker.automatic = Some(dir.clone());
        let skip = Arc::new(std::sync::atomic::AtomicBool::new(true));
        worker.handle(Cmd::BackUpOnConnect {
            dir: dir.clone(),
            skip,
        });
        let seen: Vec<Evt> = events.try_iter().collect();
        assert!(seen
            .iter()
            .any(|evt| matches!(evt, Evt::BackupSkipped { captured: None })));
        assert!(!seen.iter().any(|evt| matches!(
            evt,
            Evt::Failed(_) | Evt::Disconnected | Evt::BackedUp { .. }
        )));
        assert!(worker.device.is_some(), "the pedal stays connected");
        assert!(!dir.exists(), "no half backup is left behind");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// A pedal backed up earlier today that still holds the same presets and
    /// IRs is not read again when it connects.
    #[test]
    fn a_pedal_backed_up_today_is_not_read_again_on_connect() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        let dir = scratch_bundle("today");
        worker.automatic = Some(dir.clone());
        worker.handle(Cmd::BackUp(dir.clone()));
        assert!(
            events
                .try_iter()
                .any(|evt| matches!(evt, Evt::BackedUp { .. })),
            "the first connection backs up"
        );
        let fetched = || {
            pedal
                .lock()
                .unwrap()
                .requests
                .iter()
                .filter(|(opcode, _)| *opcode == op::FETCH_OBJECT)
                .count()
        };
        let before = fetched();
        let skip = Arc::new(std::sync::atomic::AtomicBool::new(false));
        worker.handle(Cmd::BackUpOnConnect {
            dir: dir.clone(),
            skip: skip.clone(),
        });
        let seen: Vec<Evt> = events.try_iter().collect();
        assert!(seen
            .iter()
            .any(|evt| matches!(evt, Evt::BackupCurrent { .. })));
        assert_eq!(fetched(), before, "no settings were read again");

        // A preset renamed on the pedal itself: it is read whole again.
        pedal
            .lock()
            .unwrap()
            .stored
            .insert(0, ("Elsewhere".into(), document(99.0)));
        worker.handle(Cmd::BackUpOnConnect {
            dir: dir.clone(),
            skip,
        });
        assert!(events
            .try_iter()
            .any(|evt| matches!(evt, Evt::BackedUp { .. })));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// Writing a setlist sets the automatic backup aside first, with the
    /// setlist's name inside the copy, for the Backups history to say why it
    /// exists.
    #[test]
    fn a_copy_set_aside_says_what_was_about_to_happen() {
        let root = std::env::temp_dir().join(format!("tonepush-set-aside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let automatic = root.join("automatic.hxbundle");
        std::fs::create_dir_all(&automatic).unwrap();
        let manifest = hx_usb::backup::Manifest {
            version: 1,
            device: "HX Stomp".into(),
            firmware: "3.80".into(),
            captured: 0,
            setlists: vec!["PRESETS".into()],
            presets: vec![String::new(); 3],
            more_setlists: Vec::new(),
            irs: BTreeMap::new(),
            globals: 0,
        };
        let write_manifest = || {
            std::fs::write(
                automatic.join("manifest.json"),
                serde_json::to_vec(&manifest).unwrap(),
            )
            .unwrap();
        };
        write_manifest();
        let why_of = |stamp_seconds: u64| {
            let copy = root
                .join("history")
                .join(format!("automatic {}.hxbundle", stamp_of(stamp_seconds)));
            serde_json::from_slice::<Why>(
                &std::fs::read(copy.join(crate::backups::WHY_FILE)).unwrap(),
            )
            .unwrap()
        };

        let pedal = Pedal::new();
        let (mut worker, _events) = worker(&pedal);
        worker.automatic = Some(automatic.clone());
        let before = now();
        worker.handle(Cmd::WriteSetlist {
            name: "Album release show".into(),
            slots: Vec::new(),
        });
        let copies = crate::backups::copies(&automatic, &[]);
        let set_aside: Vec<_> = copies
            .iter()
            .filter_map(|copy| match &copy.origin {
                crate::backups::Origin::SetAside(why) => Some((copy.when, why.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(set_aside.len(), 1, "one copy set aside: {set_aside:?}");
        assert!(set_aside[0].0 >= before);
        assert_eq!(
            set_aside[0].1,
            Some(Why::Setlist {
                name: "Album release show".into()
            })
        );
        assert_eq!(
            why_of(set_aside[0].0),
            Why::Setlist {
                name: "Album release show".into()
            }
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_a_protocol_error_that_sent_nothing_is_forgiven() {
        let refused = hx_usb::Error::Protocol("an assignment endpoint must be 0 to 1".into());
        assert!(!loses_session(&refused, true));
        assert!(loses_session(&refused, false));
        assert!(loses_session(&hx_usb::Error::Usb("gone".into()), true));
        assert!(loses_session(&hx_usb::Error::Timeout(1000), true));
        assert!(!loses_session(&hx_usb::Error::Device(-3), false));
    }

    /// A controller end out of range is refused before it is sent, as a
    /// protocol error, and protocol errors used to end the session: one bad
    /// value let go of the pedal. Nothing reached the wire, so nothing about
    /// the conversation changed and it carries on.
    #[test]
    fn a_request_refused_before_it_is_sent_keeps_the_pedal() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        let sent = pedal.lock().unwrap().requests.len();

        worker.handle(Cmd::SetAssignRange {
            block: 1,
            param: 0,
            value: 7.5,
            high_end: true,
        });

        let said: Vec<Evt> = events.try_iter().collect();
        assert!(said.iter().any(|e| matches!(e, Evt::Failed(_))));
        assert!(!said.iter().any(|e| matches!(e, Evt::Disconnected)));
        assert!(worker.device.is_some(), "the pedal is kept");
        assert_eq!(pedal.lock().unwrap().requests.len(), sent);

        worker.handle(Cmd::SetAssignRange {
            block: 1,
            param: 0,
            value: 0.75,
            high_end: true,
        });
        assert_eq!(
            pedal.lock().unwrap().opcodes().last(),
            Some(&op::ASSIGN_MAX_OP),
            "and the session still works"
        );
    }

    /// A tempo the pedal will not store is refused before anything else
    /// happens: no undo step for an edit that never was, nothing on the
    /// wire, and the pedal kept. A tempo it does store is one undo step.
    #[test]
    fn a_tempo_out_of_range_records_nothing() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        let sent = pedal.lock().unwrap().requests.len();

        worker.handle(Cmd::SetTempo(300.0));
        worker.handle(Cmd::SetTempo(f32::NAN));

        assert!(worker.history.is_empty(), "no undo step was recorded");
        assert_eq!(pedal.lock().unwrap().requests.len(), sent);
        assert!(worker.device.is_some());
        let said: Vec<Evt> = events.try_iter().collect();
        assert_eq!(
            said.iter().filter(|e| matches!(e, Evt::Failed(_))).count(),
            2
        );
        assert!(!said
            .iter()
            .any(|e| matches!(e, Evt::History { .. } | Evt::Disconnected)));

        worker.handle(Cmd::SetTempo(96.0));
        assert_eq!(worker.history.len(), 1);
        let buffer = hx_proto::Preset::parse(&pedal.lock().unwrap().buffer).unwrap();
        assert_eq!(buffer.tempo(), Some(96.0));
    }

    /// An audition keeps the edit buffer it displaced, to put it back. When
    /// the session drops, that buffer belongs to a session the worker no
    /// longer has, and restoring it on the next one wrote it over whatever
    /// was loaded there, the first time anything was clicked.
    #[test]
    fn an_audition_ends_with_the_session_that_held_it() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::AuditionDocument {
            key: 7,
            name: "From the cloud".into(),
            bytes: document(150.0),
        });
        assert!(worker.audition.is_some());

        pedal.lock().unwrap().unplugged = true;
        worker.poll();

        assert!(worker.device.is_none());
        assert!(worker.audition.is_none(), "nothing is left to restore");
        assert!(events
            .try_iter()
            .any(|e| matches!(e, Evt::Auditioning(None))));

        let next = Pedal::new();
        worker.opened(session(&next));
        worker.handle(Cmd::SelectBlock(1));
        assert!(
            !next.lock().unwrap().opcodes().contains(&op::WRITE_PRESET),
            "the old edit buffer is not written to the new session"
        );
    }

    /// The same when the session is lost by the restore itself: a restore
    /// that failed is kept to try again, but not past the session.
    #[test]
    fn a_restore_that_loses_the_session_does_not_keep_the_audition() {
        let pedal = Pedal::new();
        let (mut worker, _events) = worker(&pedal);
        worker.handle(Cmd::AuditionDocument {
            key: 7,
            name: "From the cloud".into(),
            bytes: document(150.0),
        });

        pedal.lock().unwrap().unplugged = true;
        worker.handle(Cmd::EndAudition);
        assert!(worker.device.is_none());
        assert!(worker.audition.is_none());

        let next = Pedal::new();
        worker.opened(session(&next));
        worker.handle(Cmd::SelectBlock(1));
        assert!(!next.lock().unwrap().opcodes().contains(&op::WRITE_PRESET));
    }

    /// Trying models in the browser puts the preset as it was aside. Put
    /// back writes it back, with the undo state it had: the tries are not
    /// steps of their own.
    #[test]
    fn tried_models_are_put_back_as_they_were() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::SetTempo(96.0));
        assert_eq!(worker.history.len(), 1);

        worker.handle(Cmd::TryModel {
            block: 1,
            model: 7,
            paired: None,
        });
        // The pretend pedal takes a model without changing its buffer; this
        // stands in for what a real one does.
        pedal.lock().unwrap().buffer = document(150.0);
        worker.handle(Cmd::TryModel {
            block: 1,
            model: 8,
            paired: None,
        });
        assert!(worker.history.is_empty(), "the tries are not undo steps");
        assert!(worker.dirty);
        let _ = events.try_iter().count();

        worker.handle(Cmd::PutBack);
        let buffer = hx_proto::Preset::parse(&pedal.lock().unwrap().buffer).unwrap();
        assert_eq!(buffer.tempo(), Some(96.0), "the preset is back as it was");
        assert_eq!(worker.history.len(), 1, "and so is its undo stack");
        assert!(worker.trial.is_none());
        assert!(events.try_iter().any(|e| matches!(e, Evt::Loaded { .. })));
    }

    /// Keeping what is being tried makes every try one undo step.
    #[test]
    fn kept_tries_are_one_undo_step() {
        let pedal = Pedal::new();
        let (mut worker, _events) = worker(&pedal);
        for model in [7, 8, 9] {
            worker.handle(Cmd::TryModel {
                block: 1,
                model,
                paired: None,
            });
        }
        worker.handle(Cmd::KeepTry);
        assert!(worker.trial.is_none());
        assert_eq!(worker.history.len(), 1);
        assert!(worker.dirty, "a kept try is an edit to save");
    }

    /// Doing anything else while a model is being tried keeps it, as the
    /// shelf always did; a Put back that arrives after has nothing to undo.
    #[test]
    fn doing_something_else_keeps_the_model_being_tried() {
        let pedal = Pedal::new();
        let (mut worker, _events) = worker(&pedal);
        worker.handle(Cmd::TryModel {
            block: 1,
            model: 7,
            paired: None,
        });
        pedal.lock().unwrap().buffer = document(150.0);
        worker.handle(Cmd::SetTempo(96.0));
        assert!(worker.trial.is_none());
        assert_eq!(
            worker.history.len(),
            2,
            "one step for the try, one for the tempo"
        );
        worker.handle(Cmd::PutBack);
        let buffer = hx_proto::Preset::parse(&pedal.lock().unwrap().buffer).unwrap();
        assert_eq!(buffer.tempo(), Some(96.0), "nothing is put back once kept");
    }

    /// A try belongs to the session it began in.
    #[test]
    fn a_try_ends_with_the_session_that_held_it() {
        let pedal = Pedal::new();
        let (mut worker, _events) = worker(&pedal);
        worker.handle(Cmd::TryModel {
            block: 1,
            model: 7,
            paired: None,
        });
        assert!(worker.trial.is_some());
        pedal.lock().unwrap().unplugged = true;
        worker.poll();
        assert!(worker.device.is_none());
        assert!(worker.trial.is_none());
    }

    /// The shapes are the ones the captures hold, argument for argument.
    #[test]
    fn notifications_are_read_the_way_the_captures_show_them() {
        let load = |step| {
            let slot = hx_proto::msgmap! { 107 => Value::Int(0), 108 => Value::Int(12) };
            state_change([1, 1, step], slot)
        };
        assert_eq!(notice(8, &load(5)), Notice::Preset);
        assert_eq!(notice(4, &load(6)), Notice::Preset);

        let object = |id, value| {
            state_change(
                [0, 9, 25],
                hx_proto::msgmap! { 118 => Value::Int(id), 119 => value },
            )
        };
        assert_eq!(notice(22, &object(28, Value::Int(12))), Notice::Preset);
        assert_eq!(notice(22, &object(16, Value::F32(120.0))), Notice::Chatter);
        assert_eq!(
            notice(22, &state_change([0, 10, 27], Value::Nil)),
            Notice::Chatter
        );

        let picked = |index| hx_proto::msgmap! { 92 => Value::Int(index) };
        assert_eq!(notice(42, &picked(1)), Notice::Snapshot(1));
        assert_eq!(notice(46, &picked(2)), Notice::Snapshot(2));
        assert_eq!(
            notice(42, &state_change([1, 1, 1], picked(0))),
            Notice::Snapshot(0),
            "the same, should a firmware wrap it like the others"
        );
        assert_eq!(notice(42, &Value::Nil), Notice::Unknown);

        let done = hx_proto::msgmap! { 102 => Value::Int(1009), 103 => Value::Int(0) };
        assert_eq!(notice(20, &done), Notice::Chatter);
        let turned = hx_proto::msgmap! { 98 => Value::Int(6), 28 => Value::Int(2) };
        assert_eq!(
            notice(30, &state_change([0, 6, 20], turned)),
            Notice::Chatter
        );
        assert_eq!(notice(77, &Value::Nil), Notice::Unknown);

        // As an HX Stomp at 3.80 announced its own stomp switch and knob.
        let stomped = hx_proto::msgmap! { 98 => Value::Int(5), 59 => Value::Bool(true) };
        assert_eq!(
            notice(49, &state_change([0, 5, 17], stomped)),
            Notice::Enabled {
                block: 5,
                enabled: true
            }
        );
        let rebuilt = hx_proto::msgmap! { 98 => Value::Int(5) };
        assert_eq!(
            notice(49, &state_change([0, 5, 10], rebuilt)),
            Notice::Chatter
        );
        assert_eq!(
            notice(30, &state_change([0, 6, 20], knob(6, 1, Value::F32(0.5)))),
            Notice::Param {
                block: 6,
                index: 1,
                value: 0.5
            }
        );
        assert_eq!(
            notice(30, &state_change([0, 6, 20], knob(6, 2, Value::Bool(true)))),
            Notice::Param {
                block: 6,
                index: 2,
                value: 1.0
            }
        );
        let pressed = hx_proto::msgmap! { 70 => Value::Int(0), 63 => Value::Bool(true) };
        assert_eq!(notice(41, &pressed), Notice::Chatter);
    }

    /// The arguments of event 30: a control and the value it took.
    fn knob(block: i64, index: i64, value: Value) -> Value {
        hx_proto::msgmap! {
            98 => Value::Int(block),
            29 => Value::Bool(true),
            26 => Value::Int(0),
            28 => Value::Int(index),
            119 => value,
        }
    }

    /// A stomp switch or a knob on the pedal has to reach the screen. Both
    /// were dropped as the echo of the editor's own edits, so the chain went
    /// on showing a block bypassed that was sounding.
    #[test]
    fn a_stomp_or_a_knob_on_the_pedal_is_shown() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        let _ = events.try_iter().count();
        assert!(!worker.dirty);

        {
            let mut pedal = pedal.lock().unwrap();
            let stomped = hx_proto::msgmap! { 98 => Value::Int(2), 59 => Value::Bool(false) };
            pedal.notify(49, state_change([0, 5, 17], stomped));
            pedal.notify(30, state_change([0, 6, 20], knob(2, 1, Value::F32(0.25))));
        }
        worker.poll();

        let said: Vec<Evt> = events.try_iter().collect();
        assert!(said.iter().any(|e| matches!(
            e,
            Evt::PedalEnabled {
                block: 2,
                enabled: false
            }
        )));
        assert!(said.iter().any(|e| matches!(
            e,
            Evt::PedalParam { block: 2, index: 1, value } if *value == 0.25
        )));
        assert!(worker.dirty, "the edit buffer changed without us");
    }

    /// The bypass of block `block`, as event 49 announces it.
    fn stomp(block: i64, enabled: bool) -> Value {
        let args = hx_proto::msgmap! { 98 => Value::Int(block), 59 => Value::Bool(enabled) };
        state_change([0, 5, 17], args)
    }

    fn pedal_edits(events: &Receiver<Evt>) -> Vec<Evt> {
        events
            .try_iter()
            .filter(|e| matches!(e, Evt::PedalEnabled { .. } | Evt::PedalParam { .. }))
            .collect()
    }

    /// A block engaged in the editor and stomped off on the pedal straight
    /// after is off. Dropping every announcement about a control written a
    /// moment ago left it shown engaged.
    #[test]
    fn a_stomp_right_after_the_editors_own_edit_is_shown() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::SetEnabled {
            block: 2,
            enabled: true,
        });
        let _ = events.try_iter().count();

        {
            let mut pedal = pedal.lock().unwrap();
            pedal.notify(49, stomp(2, true));
            pedal.notify(49, stomp(2, false));
        }
        worker.poll();

        assert!(matches!(
            pedal_edits(&events).as_slice(),
            [Evt::PedalEnabled {
                block: 2,
                enabled: false
            }]
        ));
    }

    /// A snapshot recalled on the pedal announces the bypasses it changes.
    /// They are the snapshot's state: counted as edits, picking a snapshot
    /// on a clean preset left it asking to be saved.
    #[test]
    fn a_snapshot_recalled_on_the_pedal_is_not_an_edit() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        let _ = events.try_iter().count();

        {
            let mut pedal = pedal.lock().unwrap();
            let picked = hx_proto::msgmap! { 92 => Value::Int(0) };
            pedal.notify(42, picked.clone());
            pedal.notify(49, stomp(2, true));
            pedal.notify(46, picked);
        }
        worker.poll();

        assert!(pedal_edits(&events).is_empty());
        assert!(!worker.dirty);

        // A stomp once the recall is over is an edit again.
        pedal.lock().unwrap().notify(49, stomp(2, false));
        worker.poll();
        assert_eq!(pedal_edits(&events).len(), 1);
        assert!(worker.dirty);
    }

    /// A knob turned just after a preset footswitch can arrive in the same
    /// poll as the load. It is an edit to the new preset; one turned before
    /// the load went with the old preset.
    #[test]
    fn a_knob_turned_after_a_load_on_the_pedal_marks_the_new_preset() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        let _ = events.try_iter().count();

        {
            let mut pedal = pedal.lock().unwrap();
            pedal.notify(30, state_change([0, 6, 20], knob(2, 1, Value::F32(0.1))));
            pedal.switch_to(5);
        }
        worker.poll();
        assert!(!worker.dirty, "the old preset's edit went with it");
        assert!(pedal_edits(&events).is_empty());

        {
            let mut pedal = pedal.lock().unwrap();
            pedal.switch_to(2);
            pedal.notify(30, state_change([0, 6, 20], knob(2, 1, Value::F32(0.2))));
        }
        worker.poll();
        assert!(worker.dirty, "the new preset has an edit to save");
        let said: Vec<Evt> = events.try_iter().collect();
        let loaded = said
            .iter()
            .position(|e| matches!(e, Evt::Loaded { index: 2, .. }));
        let turned = said
            .iter()
            .position(|e| matches!(e, Evt::PedalParam { .. }));
        assert!(
            loaded.is_some() && loaded < turned,
            "the edit follows the load"
        );
    }

    /// The pedal announces the editor's own writes the same way. Shown, the
    /// echo of an earlier step of a drag pulled the control back under the
    /// pointer.
    #[test]
    fn the_echo_of_the_editors_own_edit_is_not_shown() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::SetEnabled {
            block: 2,
            enabled: true,
        });
        worker.handle(Cmd::SetParam {
            block: 2,
            index: 1,
            value: 0.75,
            kind: hx_catalog::Kind::Continuous,
        });
        let _ = events.try_iter().count();

        {
            let mut pedal = pedal.lock().unwrap();
            let echoed = hx_proto::msgmap! { 98 => Value::Int(2), 59 => Value::Bool(true) };
            pedal.notify(49, state_change([0, 5, 17], echoed));
            pedal.notify(30, state_change([0, 6, 20], knob(2, 1, Value::F32(0.75))));
            // Another control of the same block was not written here.
            pedal.notify(30, state_change([0, 6, 20], knob(2, 3, Value::F32(0.1))));
        }
        worker.poll();

        let shown: Vec<Evt> = events
            .try_iter()
            .filter(|e| matches!(e, Evt::PedalEnabled { .. } | Evt::PedalParam { .. }))
            .collect();
        assert!(matches!(
            shown.as_slice(),
            [Evt::PedalParam {
                block: 2,
                index: 3,
                ..
            }]
        ));
    }

    #[test]
    fn the_active_snapshot_is_read_from_the_document() {
        let parse = |bytes: Vec<u8>| hx_proto::Preset::parse(&bytes).unwrap();
        assert_eq!(active_snapshot(&parse(document(120.0))), Some(0));
        let picked = parse(with_snapshot(&document(120.0), 2));
        assert_eq!(active_snapshot(&picked), Some(2));
        let beyond = parse(with_snapshot(&document(120.0), 9));
        assert_eq!(active_snapshot(&beyond), None, "there is no tenth snapshot");
    }

    /// A block that needed others slid out of its way, and whose model the
    /// pedal then refused, must not leave the pedal holding the slide: the
    /// editor would show one layout and the pedal play another.
    #[test]
    fn a_refused_insert_puts_back_the_blocks_it_slid() {
        let pedal = Pedal::new();
        let (mut worker, _events) = worker(&pedal);
        let original = pedal.lock().unwrap().buffer.clone();
        let parsed = hx_proto::Preset::parse(&original).unwrap();
        let (first, _) = parsed.blocks().next().expect("a block");
        let mut slid = hx_proto::Preset::parse(&original).unwrap();
        assert_eq!(slid.room_before(first), Some(first));
        assert_ne!(slid.encode(), original, "inserting here slides a block");

        pedal.lock().unwrap().refuse.insert(op::SET_MODEL, -3);
        worker.handle(Cmd::InsertBlock {
            at: first,
            model: 101,
            paired: None,
        });

        let pedal = pedal.lock().unwrap();
        let writes = pedal
            .opcodes()
            .iter()
            .filter(|op| **op == op::WRITE_PRESET)
            .count();
        assert_eq!(writes, 2, "the slide, then the document put back");
        assert_eq!(pedal.buffer, original);
        drop(pedal);
        assert!(worker.history.is_empty(), "nothing happened to undo");
        assert!(!worker.dirty);
    }

    /// The setlist each request of one kind named, in order.
    fn setlists_asked(pedal: &Arc<Mutex<Pedal>>, opcode: i64) -> Vec<i64> {
        pedal
            .lock()
            .unwrap()
            .requests
            .iter()
            .filter(|(op, _)| *op == opcode)
            .map(|(_, args)| args.get(key::SETLIST).and_then(Value::as_i64).unwrap_or(-1))
            .collect()
    }

    fn setlist_events(events: &Receiver<Evt>) -> Vec<(i64, i64)> {
        events
            .try_iter()
            .filter_map(|e| match e {
                Evt::Setlist { showing, loaded } => Some((showing, loaded)),
                _ => None,
            })
            .collect()
    }

    /// A Helix Floor has eight setlists, and the list used to open on the
    /// first whichever one the pedal was playing from.
    #[test]
    fn connecting_opens_the_list_on_the_setlist_the_pedal_plays_from() {
        let pedal = Pedal::new();
        pedal.lock().unwrap().loaded.0 = 3;
        let (_commands, cmds) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        let mut worker = Worker::new(
            cmds,
            Events {
                tx,
                repaint: RepaintSignal::default(),
            },
            None,
        );
        worker.opened(session(&pedal));

        assert_eq!(setlists_asked(&pedal, op::LIST_PRESETS), [3]);
        assert_eq!(setlist_events(&events).last(), Some(&(3, 3)));
    }

    /// Showing another setlist loads nothing; picking a preset in it loads
    /// that setlist's preset, and saving goes where the pedal says it is.
    #[test]
    fn another_setlist_is_shown_without_loading_and_picked_from_where_it_is() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);

        worker.handle(Cmd::SelectSetlist(3));
        assert!(!pedal.lock().unwrap().opcodes().contains(&op::SELECT_PRESET));
        assert_eq!(setlists_asked(&pedal, op::LIST_PRESETS).last(), Some(&3));
        // The change of setlist is said before the names it brings, or the
        // editor reads them as the loaded preset's setlist.
        let said: Vec<Evt> = events.try_iter().collect();
        let setlist_at = said.iter().position(|e| {
            matches!(
                e,
                Evt::Setlist {
                    showing: 3,
                    loaded: 0
                }
            )
        });
        let names_at = said.iter().position(|e| matches!(e, Evt::Presets(_)));
        assert!(
            setlist_at.is_some() && setlist_at < names_at,
            "setlist first"
        );

        worker.handle(Cmd::SelectPreset(5));
        assert_eq!(setlists_asked(&pedal, op::SELECT_PRESET), [3]);
        assert_eq!(setlist_events(&events).last(), Some(&(3, 3)));
    }

    /// The title bar renames the loaded preset, not the slot with the same
    /// number in a setlist that is only being browsed; and emptying that slot
    /// leaves the loaded preset alone.
    #[test]
    fn renaming_and_emptying_while_browsing_reach_the_right_preset() {
        let pedal = Pedal::new();
        let (mut worker, _events) = worker(&pedal);
        worker.handle(Cmd::SelectSetlist(3));

        worker.handle(Cmd::RenameLoaded("Kept".into()));
        assert_eq!(setlists_asked(&pedal, op::RENAME_PRESET), [0]);
        assert_eq!(worker.shown.name, "Kept");

        worker.handle(Cmd::Rename {
            index: 2,
            name: "Browsed".into(),
        });
        assert_eq!(setlists_asked(&pedal, op::RENAME_PRESET), [0, 3]);
        assert_eq!(
            worker.shown.name, "Kept",
            "slot 2 of setlist 3 is not loaded"
        );

        let reads = |pedal: &Arc<Mutex<Pedal>>| {
            pedal
                .lock()
                .unwrap()
                .opcodes()
                .iter()
                .filter(|op| **op == op::READ_PRESET)
                .count()
        };
        let before = reads(&pedal);
        worker.handle(Cmd::ClearPreset(2));
        assert_eq!(reads(&pedal), before, "the loaded preset was not emptied");
    }

    /// The pedal changing setlist by itself takes a list showing its old
    /// setlist along, and leaves one somebody is browsing where it is.
    #[test]
    fn the_list_follows_the_pedal_to_another_setlist_unless_it_is_browsing() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        let move_pedal = |setlist: i64, index: i64| {
            let mut pedal = pedal.lock().unwrap();
            let (name, document) = pedal.stored[&index].clone();
            pedal.loaded = (setlist, index, name);
            pedal.buffer = document;
            pedal.announce_load(index);
        };

        move_pedal(4, 5);
        worker.poll();
        assert_eq!(setlist_events(&events).last(), Some(&(4, 4)));

        worker.handle(Cmd::SelectSetlist(6));
        move_pedal(1, 2);
        worker.poll();
        assert_eq!(setlist_events(&events).last(), Some(&(6, 1)));
    }

    /// A preset loaded from the pedal's own footswitches has to replace the
    /// one on screen and take the old one's undo history and unsaved flag
    /// with it. Kept, undo wrote the old preset over the new one's buffer and
    /// Save wrote the old edits into the new one's slot.
    #[test]
    fn a_preset_loaded_on_the_pedal_takes_the_old_history_with_it() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::SetTempo(100.0));
        assert_eq!(worker.history.len(), 1);
        assert!(worker.dirty);
        let _ = events.try_iter().count();

        pedal.lock().unwrap().switch_to(5);
        worker.poll();

        assert!(worker.history.is_empty());
        assert!(!worker.dirty);
        let said: Vec<Evt> = events.try_iter().collect();
        assert!(said.iter().any(|e| matches!(
            e,
            Evt::Loaded { index: 5, name, dirty: false, .. } if name == "Lead"
        )));
        assert!(said
            .iter()
            .any(|e| matches!(e, Evt::History { undo: 0, redo: 0 })));

        let asked = pedal.lock().unwrap().requests.len();
        worker.handle(Cmd::Undo);
        let pedal = pedal.lock().unwrap();
        assert!(
            !pedal.opcodes()[asked..].contains(&op::WRITE_PRESET),
            "undo has nothing of the old preset's to write"
        );
        let buffer = hx_proto::Preset::parse(&pedal.buffer).unwrap();
        assert_eq!(buffer.tempo(), Some(90.0), "the new preset is untouched");
    }

    /// The pedal announces a switch the editor asked for the same way, often
    /// after the switch has been shown. The echo costs one question about
    /// which preset is loaded, and nothing more.
    #[test]
    fn the_echo_of_a_switch_the_editor_asked_for_is_not_followed_twice() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::SelectPreset(5));
        assert!(events
            .try_iter()
            .any(|e| matches!(e, Evt::Loaded { index: 5, .. })));

        pedal.lock().unwrap().announce_load(5);
        let asked = pedal.lock().unwrap().requests.len();
        worker.poll();

        assert_eq!(pedal.lock().unwrap().opcodes()[asked..], [op::PRESET_INFO]);
        assert!(!events.try_iter().any(|e| matches!(e, Evt::Loaded { .. })));
    }

    /// A switch the pedal makes while the worker is busy can go unannounced:
    /// a write's own wait reads the events channel too. The next reload that
    /// asks which preset is loaded still notices.
    #[test]
    fn a_switch_noticed_by_a_later_read_still_drops_the_old_history() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::SetTempo(100.0));
        pedal.lock().unwrap().switch_quietly(5);
        let _ = events.try_iter().count();

        worker.handle(Cmd::SelectSnapshot(1));

        assert!(worker.history.is_empty());
        assert!(!worker.dirty);
        assert!(events.try_iter().any(|e| matches!(
            e,
            Evt::Loaded {
                index: 5,
                dirty: false,
                ..
            }
        )));
    }

    /// A snapshot picked on the pedal is the same preset in another state:
    /// the bar follows it, and the history and the unsaved changes stay.
    #[test]
    fn a_snapshot_picked_on_the_pedal_is_shown_and_keeps_the_edits() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::SetTempo(100.0));
        let _ = events.try_iter().count();
        {
            let mut pedal = pedal.lock().unwrap();
            pedal.buffer = with_snapshot(&pedal.buffer, 2);
            pedal.notify(42, hx_proto::msgmap! { key::SNAPSHOT => Value::Int(2) });
        }

        worker.poll();

        assert_eq!(worker.history.len(), 1);
        assert!(worker.dirty);
        assert!(events.try_iter().any(|e| matches!(
            e,
            Evt::Loaded {
                index: 2,
                snapshot: Some(2),
                dirty: true,
                ..
            }
        )));

        // Its second announcement finds it already shown.
        pedal
            .lock()
            .unwrap()
            .notify(46, hx_proto::msgmap! { key::SNAPSHOT => Value::Int(2) });
        let asked = pedal.lock().unwrap().requests.len();
        worker.poll();
        assert_eq!(pedal.lock().unwrap().requests.len(), asked);
    }

    /// One poll can carry both: an event that calls for a check, and a
    /// snapshot. A check that finds the same preset loaded still lets the
    /// snapshot through.
    #[test]
    fn a_snapshot_is_shown_even_when_a_check_finds_the_same_preset() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        {
            let mut pedal = pedal.lock().unwrap();
            pedal.buffer = with_snapshot(&pedal.buffer, 1);
            pedal.notify(77, Value::Nil);
            pedal.notify(42, hx_proto::msgmap! { key::SNAPSHOT => Value::Int(1) });
            pedal.coalesce(2);
        }

        worker.poll();

        assert!(events.try_iter().any(|e| matches!(
            e,
            Evt::Loaded {
                index: 2,
                snapshot: Some(1),
                ..
            }
        )));
    }

    /// A pedal in the middle of a load may refuse to say which preset it
    /// has. That is patience rather than news: nothing is reported, and the
    /// next poll asks again even when nothing more has been announced.
    #[test]
    fn a_pedal_too_busy_to_say_which_preset_is_asked_again() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        {
            let mut pedal = pedal.lock().unwrap();
            pedal.switch_quietly(5);
            let slot = hx_proto::msgmap! { 107 => Value::Int(0), 108 => Value::Int(5) };
            pedal.notify(8, state_change([1, 1, 5], slot));
            pedal.refuse.insert(op::PRESET_INFO, -3);
        }

        worker.poll();
        assert!(worker.device.is_some());
        assert!(!events
            .try_iter()
            .any(|e| matches!(e, Evt::Failed(_) | Evt::Loaded { .. })));

        pedal.lock().unwrap().refuse.clear();
        worker.poll();
        assert!(events
            .try_iter()
            .any(|e| matches!(e, Evt::Loaded { index: 5, .. })));
    }

    /// Once a preset is loaded the pedal ticks every 75 ms, and it echoes
    /// every edit back. None of that is a reason to ask it anything.
    #[test]
    fn chatter_is_not_a_reason_to_ask_the_pedal_anything() {
        let pedal = Pedal::new();
        let (mut worker, _events) = worker(&pedal);
        {
            let mut pedal = pedal.lock().unwrap();
            pedal.notify(22, state_change([0, 10, 27], Value::Nil));
            let turned = hx_proto::msgmap! { 98 => Value::Int(1), 119 => Value::F32(0.5) };
            pedal.notify(30, state_change([0, 6, 20], turned));
        }
        let asked = pedal.lock().unwrap().requests.len();

        worker.poll();
        worker.poll();

        assert_eq!(pedal.lock().unwrap().requests.len(), asked);
    }

    /// No footswitch has been captured, so an event never seen before is
    /// taken as a possible switch and settled by asking.
    #[test]
    fn an_event_never_seen_still_checks_which_preset_is_loaded() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        {
            let mut pedal = pedal.lock().unwrap();
            pedal.switch_quietly(5);
            pedal.notify(77, Value::Nil);
        }

        worker.poll();

        assert!(events
            .try_iter()
            .any(|e| matches!(e, Evt::Loaded { index: 5, .. })));
    }

    /// The editor moves its selection when it asks for a preset. A switch
    /// the pedal refuses is answered with what is still loaded, so the
    /// selection goes back, and the edits stay: the buffer was not touched.
    #[test]
    fn a_refused_switch_says_which_preset_is_still_loaded() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::SetTempo(100.0));
        pedal.lock().unwrap().refuse.insert(op::SELECT_PRESET, -3);
        let _ = events.try_iter().count();

        worker.handle(Cmd::SelectPreset(5));

        assert!(worker.device.is_some());
        assert_eq!(worker.history.len(), 1);
        assert!(worker.dirty);
        assert!(events.try_iter().any(|e| matches!(
            e,
            Evt::Loaded {
                index: 2,
                dirty: true,
                ..
            }
        )));
    }

    /// The same for a file loaded into another slot, and for a snapshot.
    #[test]
    fn a_refused_load_or_snapshot_says_what_is_still_there() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        {
            let mut pedal = pedal.lock().unwrap();
            pedal.refuse.insert(op::SELECT_PRESET, -3);
            pedal.refuse.insert(op::SELECT_SNAPSHOT, -46);
        }

        worker.handle(Cmd::LoadDocument {
            dest: 5,
            bytes: document(150.0),
        });
        assert!(events
            .try_iter()
            .any(|e| matches!(e, Evt::Loaded { index: 2, .. })));
        assert!(
            !pedal.lock().unwrap().opcodes().contains(&op::WRITE_PRESET),
            "nothing is written over the preset still loaded"
        );

        worker.handle(Cmd::SelectSnapshot(2));
        assert!(events.try_iter().any(|e| matches!(
            e,
            Evt::Loaded {
                snapshot: Some(0),
                ..
            }
        )));
    }

    /// "Save, then load" is one request. A save that fails switches nothing
    /// and says what is still loaded, so the edits it could not save are
    /// still there to save, and what waited on the switch never runs.
    #[test]
    fn a_save_that_fails_switches_nothing() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::SetTempo(100.0));
        pedal.lock().unwrap().refuse.insert(op::SAVE_PRESET, -3);
        let _ = events.try_iter().count();

        worker.handle(Cmd::Switch {
            index: 5,
            save: true,
            then: vec![Cmd::CopyPreset],
        });

        {
            let pedal = pedal.lock().unwrap();
            assert!(!pedal.opcodes().contains(&op::SELECT_PRESET));
            assert_eq!(pedal.loaded.1, 2);
        }
        assert!(worker.dirty);
        let said: Vec<Evt> = events.try_iter().collect();
        assert!(!said.iter().any(|e| matches!(e, Evt::Copied { .. })));
        assert!(said.iter().any(|e| matches!(
            e,
            Evt::Loaded {
                index: 2,
                dirty: true,
                ..
            }
        )));
    }

    /// A switch that fails runs nothing after it: a paste meant for another
    /// preset must not land on the one still loaded, nor its name on that
    /// preset's slot.
    #[test]
    fn a_switch_that_fails_runs_nothing_after_it() {
        let pedal = Pedal::new();
        let (mut worker, _events) = worker(&pedal);
        pedal.lock().unwrap().refuse.insert(op::SELECT_PRESET, -3);

        worker.handle(Cmd::Switch {
            index: 5,
            save: false,
            then: vec![
                Cmd::PastePreset(document(150.0)),
                Cmd::Rename {
                    index: 5,
                    name: "Pasted".into(),
                },
            ],
        });

        let opcodes = pedal.lock().unwrap().opcodes();
        assert!(!opcodes.contains(&op::WRITE_PRESET));
        assert!(!opcodes.contains(&op::RENAME_PRESET));
    }

    /// When both work, the save lands in the preset that was loaded, and
    /// what waited runs on the one asked for.
    #[test]
    fn save_then_switch_saves_the_old_preset_and_works_on_the_new() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::SetTempo(100.0));
        let _ = events.try_iter().count();

        worker.handle(Cmd::Switch {
            index: 5,
            save: true,
            then: vec![Cmd::CopyPreset],
        });

        let tempo = |bytes: &[u8]| hx_proto::Preset::parse(bytes).unwrap().tempo();
        {
            let pedal = pedal.lock().unwrap();
            assert_eq!(
                tempo(&pedal.stored[&2].1),
                Some(100.0),
                "the edit was saved"
            );
            assert_eq!(pedal.loaded.1, 5);
        }
        let copied = events.try_iter().find_map(|e| match e {
            Evt::Copied { name, blob } => Some((name, blob)),
            _ => None,
        });
        let (name, blob) = copied.expect("the copy ran after the switch");
        assert_eq!(name, "Lead");
        assert_eq!(tempo(&blob), Some(90.0));
    }

    /// An audition says whether the buffer it puts aside had changes, since
    /// its own reads clean; saving on the way to another preset saves those
    /// changes, not the cloud Tone that was sounding.
    #[test]
    fn an_audition_says_what_it_put_aside_and_a_save_saves_that() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::SetTempo(100.0));
        let _ = events.try_iter().count();

        worker.handle(Cmd::AuditionDocument {
            key: 7,
            name: "From the cloud".into(),
            bytes: document(150.0),
        });
        let said: Vec<Evt> = events.try_iter().collect();
        assert!(said
            .iter()
            .any(|e| matches!(e, Evt::AuditionPutAside { dirty: true })));
        assert!(!worker.dirty, "the audition itself reads clean");

        worker.handle(Cmd::Switch {
            index: 5,
            save: true,
            then: Vec::new(),
        });
        let tempo = |bytes: &[u8]| hx_proto::Preset::parse(bytes).unwrap().tempo();
        let pedal = pedal.lock().unwrap();
        assert_eq!(
            tempo(&pedal.stored[&2].1),
            Some(100.0),
            "the edit the audition put aside was saved"
        );
        assert_eq!(pedal.loaded.1, 5);
    }

    /// Stepping through the library with the arrow keys queues an audition
    /// per row; only the row stopped on is written to the pedal, and the
    /// first request of another kind follows it.
    #[test]
    fn a_run_of_auditions_plays_only_the_last() {
        let (commands, cmds) = mpsc::channel();
        let (tx, _events) = mpsc::channel();
        let worker = Worker::new(
            cmds,
            Events {
                tx,
                repaint: RepaintSignal::default(),
            },
            None,
        );
        let audition = |key: i64| Cmd::AuditionDocument {
            key,
            name: format!("Tone {key}"),
            bytes: Vec::new(),
        };
        commands.send(audition(2)).unwrap();
        commands.send(audition(3)).unwrap();
        commands.send(Cmd::SelectBlock(1)).unwrap();
        commands.send(audition(4)).unwrap();

        let (cmd, next) = worker.gather(audition(1));
        assert!(matches!(cmd, Cmd::AuditionDocument { key: 3, .. }));
        assert!(matches!(next, Some(Cmd::SelectBlock(1))));
        assert!(
            matches!(
                worker.cmds.try_recv(),
                Ok(Cmd::AuditionDocument { key: 4, .. })
            ),
            "what comes after waits its turn"
        );
        let (cmd, next) = worker.gather(Cmd::SelectBlock(2));
        assert!(matches!(cmd, Cmd::SelectBlock(2)) && next.is_none());
    }

    /// A tone that cannot be played says so under the key it was asked for,
    /// and nothing is set aside for it.
    #[test]
    fn an_unreadable_tone_is_refused_under_its_key() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::AuditionDocument {
            key: 9,
            name: "Broken".into(),
            bytes: vec![1, 2, 3],
        });
        let said: Vec<Evt> = events.try_iter().collect();
        assert!(said.iter().any(|e| matches!(e, Evt::AuditionFailed(9))));
        assert!(worker.audition.is_none());
        assert!(!pedal.lock().unwrap().opcodes().contains(&op::WRITE_PRESET));
    }

    /// The tempo of what the pretend pedal has in its edit buffer now.
    fn buffer_tempo(pedal: &Arc<Mutex<Pedal>>) -> Option<f32> {
        hx_proto::Preset::parse(&pedal.lock().unwrap().buffer).and_then(|preset| preset.tempo())
    }

    /// An edit made while a tone is auditioned stays in the audition, and
    /// Put back still restores the preset set aside exactly, with the undo
    /// history it had.
    #[test]
    fn an_edit_during_an_audition_stays_in_it_until_put_back() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::SetTempo(100.0));
        let before = worker.history.len();
        worker.handle(Cmd::AuditionDocument {
            key: 7,
            name: "Dream Pop".into(),
            bytes: document(150.0),
        });
        let _ = events.try_iter().count();

        worker.handle(Cmd::SetTempo(130.0));
        assert!(
            worker.audition.is_some(),
            "the edit did not end the audition"
        );
        assert_eq!(buffer_tempo(&pedal), Some(130.0));
        assert_eq!(worker.history.len(), 1, "the audition has its own history");
        assert!(!events
            .try_iter()
            .any(|e| matches!(e, Evt::Auditioning(None))));

        worker.handle(Cmd::EndAudition);
        assert!(worker.audition.is_none());
        assert_eq!(
            buffer_tempo(&pedal),
            Some(100.0),
            "back as it was set aside"
        );
        assert_eq!(worker.history.len(), before, "with its own history");
        assert!(worker.dirty, "and its changes");
    }

    /// Keep keeps what is heard, the edit included; the preset set aside is
    /// one undo step under it.
    #[test]
    fn keep_keeps_the_edits_made_during_an_audition() {
        let pedal = Pedal::new();
        let (mut worker, _events) = worker(&pedal);
        worker.handle(Cmd::AuditionDocument {
            key: 7,
            name: "Dream Pop".into(),
            bytes: document(150.0),
        });
        worker.handle(Cmd::SetTempo(130.0));
        worker.handle(Cmd::KeepAudition);

        assert!(worker.audition.is_none());
        assert_eq!(buffer_tempo(&pedal), Some(130.0));
        assert!(worker.dirty);
        let undone = worker.history.last().cloned().expect("one step to undo");
        assert_eq!(
            hx_proto::Preset::parse(&undone).and_then(|preset| preset.tempo()),
            Some(120.0),
            "undo brings back the preset that was set aside"
        );
    }

    /// Stepping to another tone drops the edits made to the one before, and
    /// their undo steps; what was set aside stays the baseline.
    #[test]
    fn stepping_to_another_tone_drops_the_edits_to_the_last() {
        let pedal = Pedal::new();
        let (mut worker, _events) = worker(&pedal);
        worker.handle(Cmd::AuditionDocument {
            key: 7,
            name: "Dream Pop".into(),
            bytes: document(150.0),
        });
        worker.handle(Cmd::SetTempo(130.0));
        worker.handle(Cmd::AuditionDocument {
            key: 8,
            name: "Doom Fuzz".into(),
            bytes: document(90.0),
        });

        assert_eq!(buffer_tempo(&pedal), Some(90.0));
        assert!(worker.history.is_empty(), "the edit went with Dream Pop");
        assert!(!worker.dirty);
        worker.handle(Cmd::EndAudition);
        assert_eq!(
            buffer_tempo(&pedal),
            Some(120.0),
            "the baseline is the first one"
        );
    }

    /// What leaves the preset, or writes the pedal's memory, puts the
    /// audition back first; what only edits or reads does not.
    #[test]
    fn only_leaving_the_preset_or_writing_ends_an_audition() {
        assert!(ends_audition(&Cmd::SelectPreset(3)));
        assert!(ends_audition(&Cmd::SavePreset));
        assert!(ends_audition(&Cmd::PushSetlist(Vec::new())));
        assert!(ends_audition(&Cmd::Disconnect));
        assert!(!ends_audition(&Cmd::SetTempo(100.0)));
        assert!(!ends_audition(&Cmd::Undo));
        assert!(!ends_audition(&Cmd::SelectSnapshot(1)));
        assert!(!ends_audition(&Cmd::ListIrs));
        assert!(!ends_audition(&Cmd::ReadSwitches));
    }

    /// A copied block is the block, not the slot it sat in: pasted after
    /// switching presets it is still the block that was copied, where a
    /// remembered slot number pasted the new preset's own block from there.
    #[test]
    fn a_copied_block_pastes_as_it_was_into_another_preset() {
        let pedal = Pedal::new();
        let block = |document: &[u8], slot| {
            hx_proto::Preset::parse(document)
                .unwrap()
                .copy_slot(slot)
                .unwrap()
        };
        let copied = {
            // Lead's slot 1 holds another block than Clean's.
            let mut pedal = pedal.lock().unwrap();
            let mut lead = hx_proto::Preset::parse(&pedal.stored[&5].1).unwrap();
            let other = lead.copy_slot(2).unwrap();
            assert!(lead.paste_slot(1, &other));
            pedal.stored.get_mut(&5).unwrap().1 = lead.encode();
            let copied = block(&pedal.buffer, 1);
            assert!(copied != other, "the two slots must differ to tell");
            copied
        };
        let (mut worker, _events) = worker(&pedal);

        worker.handle(Cmd::CopyBlock(1));
        worker.handle(Cmd::SelectPreset(5));
        worker.handle(Cmd::PasteBlock(7));

        let pedal = pedal.lock().unwrap();
        assert_eq!(pedal.loaded.1, 5);
        assert!(block(&pedal.buffer, 7) == copied);
    }

    /// A copy that finds nothing leaves nothing to paste, rather than an
    /// older copy that would land as though it were this one.
    #[test]
    fn a_copy_that_finds_no_block_leaves_nothing_to_paste() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        worker.handle(Cmd::CopyBlock(1));
        worker.handle(Cmd::CopyBlock(999));
        let _ = events.try_iter().count();
        let asked = pedal.lock().unwrap().requests.len();

        worker.handle(Cmd::PasteBlock(7));

        assert!(events.try_iter().any(|e| matches!(e, Evt::Failed(_))));
        assert_eq!(pedal.lock().unwrap().requests.len(), asked);
    }

    /// A short WAV on disk, named for the test that wrote it.
    fn wav(name: &str) -> std::path::PathBuf {
        let file = std::env::temp_dir().join(format!("tonepush-{}-{name}.wav", std::process::id()));
        crate::wav::write(&file, &[1.0, 0.5, 0.25, 0.0], 48_000).unwrap();
        file
    }

    /// Several files dropped at once each take a slot of their own, chosen
    /// from the pedal's list as each upload starts, and an occupied slot is
    /// never written over.
    #[test]
    fn impulse_responses_dropped_together_each_get_a_free_slot() {
        let pedal = Pedal::new();
        pedal.lock().unwrap().irs = vec![(0, "Already here".into())];
        let (mut worker, events) = worker(&pedal);
        let (first, second) = (wav("first-cab"), wav("second-cab"));

        worker.handle(Cmd::LoadIr(first.clone()));
        worker.handle(Cmd::LoadIr(second.clone()));

        let mut irs = pedal.lock().unwrap().irs.clone();
        irs.sort();
        let names = |file: &std::path::Path| {
            let stem = file.file_stem().unwrap().to_str().unwrap();
            stem.chars().take(20).collect::<String>()
        };
        assert_eq!(
            irs,
            vec![
                (0, "Already here".to_owned()),
                (1, names(&first)),
                (2, names(&second)),
            ]
        );
        assert!(events
            .try_iter()
            .any(|e| matches!(e, Evt::Irs(list) if list.len() == 3)));
        let _ = std::fs::remove_file(first);
        let _ = std::fs::remove_file(second);
    }

    /// A file that is not a WAV is turned away before the pedal hears of
    /// it, and a full pedal is told so rather than written over.
    #[test]
    fn an_impulse_response_that_cannot_go_anywhere_is_not_sent() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        let asked = pedal.lock().unwrap().requests.len();

        worker.handle(Cmd::LoadIr("/nonexistent/cab.wav".into()));
        assert_eq!(pedal.lock().unwrap().requests.len(), asked);
        assert!(events.try_iter().any(|e| matches!(e, Evt::Failed(_))));
        assert!(worker.device.is_some());

        pedal.lock().unwrap().irs = (0..IR_SLOTS).map(|slot| (slot, "full".into())).collect();
        let file = wav("one-too-many");
        worker.handle(Cmd::LoadIr(file.clone()));
        assert!(!pedal.lock().unwrap().opcodes().contains(&op::UPLOAD_IR));
        assert!(events.try_iter().any(|e| matches!(e, Evt::Failed(_))));
        let _ = std::fs::remove_file(file);
    }

    /// Quit is the last thing the window sends. The worker runs what was
    /// queued before it, puts an audition's sound back, lets the pedal go
    /// and stops, so the process can wait for it instead of cutting it off.
    #[test]
    fn quitting_finishes_the_queue_and_lets_the_pedal_go() {
        let pedal = Pedal::new();
        let (commands, cmds) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        let mut worker = Worker::new(
            cmds,
            Events {
                tx,
                repaint: RepaintSignal::default(),
            },
            None,
        );
        worker.opened(session(&pedal));
        commands
            .send(Cmd::AuditionDocument {
                key: 7,
                name: "From the cloud".into(),
                bytes: document(150.0),
            })
            .unwrap();
        commands.send(Cmd::Quit).unwrap();

        let thread = std::thread::spawn(move || worker.run());
        let deadline = Instant::now() + Duration::from_secs(20);
        while !thread.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(thread.is_finished(), "the worker stopped");
        let buffer = hx_proto::Preset::parse(&pedal.lock().unwrap().buffer).unwrap();
        assert_eq!(buffer.tempo(), Some(120.0), "the sound from before is back");
        assert!(events.try_iter().any(|e| matches!(e, Evt::Disconnected)));
        drop(commands);
    }

    /// The other side of that rule: a failure on the wire still ends the
    /// session, however early it came.
    #[test]
    fn a_transport_failure_still_lets_the_pedal_go() {
        let pedal = Pedal::new();
        let (mut worker, events) = worker(&pedal);
        pedal.lock().unwrap().unplugged = true;

        worker.handle(Cmd::SelectBlock(1));

        assert!(worker.device.is_none());
        assert!(events.try_iter().any(|e| matches!(e, Evt::Disconnected)));
    }
}
