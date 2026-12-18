//! Wire protocol for Line 6 HX-family devices.
//!
//! The protocol has four layers, each of which this crate models separately so
//! that a capture, a live device and a test can all be driven through the same
//! code:
//!
//! 1. [`frame`] - bulk transfers on endpoint `0x01`/`0x81`, length-prefixed and
//!    padded to four bytes.
//! 2. [`frame::ChannelHeader`] - several independent channels multiplexed over
//!    those frames, each a reliable byte stream with cumulative acknowledgement.
//! 3. [`rpc::StreamReader`] - length-prefixed messages carved out of a channel's
//!    byte stream.
//! 4. [`rpc::Message`] - MessagePack request/response/notification.
//!
//! Nothing here performs I/O; see `hx-usb` for a transport.
//!
//! This crate has no dependencies, deliberately, so that a test, a capture
//! decoder or an Android shim can use it without pulling in a transport. That
//! is why its error types are written by hand rather than with `thiserror`, as
//! the other crates do.
//!
//! ```
//! use hx_proto::{frame::Frame, msgmap, msgpack::Value, rpc::{key, op, Message}};
//!
//! let request = Message::Request {
//!     txn: 1000,
//!     opcode: op::SELECT_PRESET,
//!     args: msgmap! { key::SETLIST => Value::Int(0), key::PRESET_INDEX => Value::Int(12) },
//! };
//! let frame = Frame::new(0x1001, 0x03ef, request.encode());
//! assert_eq!(frame.encode().unwrap().len() % 4, 0);
//! ```

pub mod frame;
pub mod msgpack;
pub mod preset;
pub mod rpc;
pub mod settings;

pub use frame::{ChannelHeader, ChannelId, Frame};
pub use msgpack::Value;
pub use preset::{Preset, Snapshot};
pub use rpc::Message;

/// Line 6's USB vendor id.
pub const VENDOR_ID: u16 = 0x0E41;

/// Endpoint carrying editor traffic to the device.
pub const EP_OUT: u8 = 0x01;
/// Endpoint carrying editor traffic from the device.
pub const EP_IN: u8 = 0x81;
/// The vendor-specific interface the editor protocol lives on.
pub const INTERFACE: u8 = 0;

/// A device this crate knows how to talk to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceProfile {
    pub product_id: u16,
    pub name: &'static str,
    /// Number of user preset slots.
    pub presets: u16,
    /// Preset letters shown in each front-panel bank.
    pub presets_per_bank: u8,
    /// How many footswitches a bypass can be put on. Three on an HX Stomp,
    /// which is why its assign page offers five: FS1 to FS5 counts the two on
    /// the sides that a Stomp does not have and a Helix does.
    pub switches: u8,
    /// Family and member ids, as reported by a MIDI identity request and stored
    /// in `.hlx` files - HX Stomp is `0x00210006`.
    pub device_id: u32,
    /// Whether its snapshots light in a colour of their own that TonePush may
    /// change. Every device's presets carry the field, but only a Helix Floor
    /// has been seen to show it.
    pub snapshot_colours: bool,
    /// What each path's DSP holds, in hundredths of HX Edit's load units, so
    /// that adding up block costs is exact. `None` where it was never
    /// measured: nothing is held back from such a device.
    pub dsp_budget: Option<u32>,
    /// How the device numbers what can drive a parameter.
    pub controls: rpc::ControlLayout,
    /// Whether an impulse response read is closed with END, as an upload is.
    /// Without it an HX Stomp (3.80) stays on "transferring data" after the
    /// read, even once the session has closed. Unmeasured elsewhere.
    pub closes_ir_reads: bool,
    /// Whether a session ends with a bare 0x02 frame on each channel, as HX
    /// Edit quits. Without it a Helix Floor (3.80) stops updating its display
    /// once the session has gone, at the next preset switch, until power
    /// cycled. On an HX Stomp it kept the next session from opening.
    pub closes_sessions: bool,
    /// How many stream bytes the device lets the host have outstanding on a
    /// channel: its acknowledgement is the bytes it has taken plus this, and
    /// a large send waits for room rather than go past it. 0x200 on an HX
    /// Stomp (3.80), where sending past it stops the pedal taking writes
    /// until its power is pulled. `None` where it was never measured: such a
    /// device is sent to as before, paced by reading between chunks.
    pub send_window: Option<u32>,
    /// The Input block's "Input From" menu as HX Edit offers it on this
    /// device, as `(value, name)` with the value opcode 42 carries, where it
    /// is not the generic `input_type` menu in `HelixControls.json`. `None`
    /// uses that menu.
    pub input_menu: Option<&'static [(i64, &'static str)]>,
}

impl DeviceProfile {
    /// Read either a zero-based index or this device's front-panel label.
    pub fn parse_slot(&self, text: &str) -> Option<i64> {
        rpc::parse_slot_for(text, self.presets_per_bank)
    }

    /// Render a zero-based preset index as this device shows it.
    pub fn slot_label(&self, index: i64) -> String {
        rpc::slot_label_for(index, self.presets_per_bank)
    }
}

pub const HX_STOMP: DeviceProfile = DeviceProfile {
    product_id: 0x4246,
    name: "HX Stomp",
    presets: 126,
    presets_per_bank: 3,
    switches: 5,
    device_id: 0x0021_0006,
    snapshot_colours: false,
    dsp_budget: None,
    controls: rpc::ControlLayout::Stomp,
    closes_ir_reads: true,
    closes_sessions: false,
    send_window: Some(0x200),
    // Its three inputs, as HX Edit 3.82 sends them for an HX Stomp at 3.80.
    // The generic menu has 17 entries numbered otherwise: there 4 is Variax
    // and 6 is Mic, and 15 (its USB 5/6) selects nothing on a Stomp.
    input_menu: Some(&[(1, "Main L/R"), (4, "Return L/R"), (6, "USB 5/6")]),
};
pub const HX_STOMP_XL: DeviceProfile = DeviceProfile {
    product_id: 0x4253,
    name: "HX Stomp XL",
    presets: 128,
    presets_per_bank: 3,
    switches: 8,
    device_id: 0x0021_000B,
    snapshot_colours: false,
    dsp_budget: None,
    controls: rpc::ControlLayout::Stomp,
    closes_ir_reads: false,
    closes_sessions: false,
    send_window: None,
    input_menu: None,
};
pub const HELIX_FLOOR: DeviceProfile = DeviceProfile {
    product_id: 0x4248,
    name: "Helix Floor",
    presets: 128,
    // 32 banks of A to D, confirmed on a Floor: its fourth preset is 01D.
    presets_per_bank: 4,
    // FS1 to FS11 take assignments, as its own menu lists them; FS12 is
    // Tap/Tuner. The pedal's own footswitch numbers address them, so
    // switch 9 is the second on the lower row.
    switches: 11,
    device_id: 0x0021_0001,
    snapshot_colours: true,
    // 75 per path, measured at firmware 3.80 by placing blocks until the
    // pedal refused one: 68 + 7.00 fits and 68 + 7.01 does not, on either
    // path. The Rack and LT are likely the same, but nobody has measured.
    dsp_budget: Some(7500),
    controls: rpc::ControlLayout::Helix,
    closes_ir_reads: false,
    closes_sessions: true,
    send_window: None,
    input_menu: None,
};
pub const HELIX_RACK: DeviceProfile = DeviceProfile {
    product_id: 0x4249,
    name: "Helix Rack",
    presets: 128,
    presets_per_bank: 3,
    switches: 10,
    device_id: 0x0021_0002,
    snapshot_colours: false,
    dsp_budget: None,
    controls: rpc::ControlLayout::Stomp,
    closes_ir_reads: false,
    closes_sessions: false,
    send_window: None,
    input_menu: None,
};
pub const HELIX_LT: DeviceProfile = DeviceProfile {
    product_id: 0x424A,
    name: "Helix LT",
    presets: 128,
    presets_per_bank: 3,
    switches: 10,
    device_id: 0x0021_0004,
    snapshot_colours: false,
    dsp_budget: None,
    controls: rpc::ControlLayout::Stomp,
    closes_ir_reads: false,
    closes_sessions: false,
    send_window: None,
    input_menu: None,
};
pub const HX_EFFECTS: DeviceProfile = DeviceProfile {
    product_id: 0x4245,
    name: "HX Effects",
    presets: 128,
    presets_per_bank: 4,
    switches: 6,
    device_id: 0x0021_0005,
    snapshot_colours: false,
    dsp_budget: None,
    controls: rpc::ControlLayout::Stomp,
    closes_ir_reads: false,
    closes_sessions: false,
    send_window: None,
    input_menu: None,
};

/// Every device profile we recognise.
///
/// These are the six hardware families HX Edit 3.80 speaks this protocol to.
/// POD Go and HX One use their own editors and are not presumed compatible
/// merely because they share some models with the Helix/HX family.
pub const PROFILES: &[DeviceProfile] = &[
    HELIX_FLOOR,
    HELIX_RACK,
    HELIX_LT,
    HX_EFFECTS,
    HX_STOMP,
    HX_STOMP_XL,
];

pub fn profile_for(product_id: u16) -> Option<&'static DeviceProfile> {
    PROFILES.iter().find(|p| p.product_id == product_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hx_edit_device_is_recognised_by_its_usb_product_id() {
        let expected = [
            (0x4248, HELIX_FLOOR),
            (0x4249, HELIX_RACK),
            (0x424A, HELIX_LT),
            (0x4245, HX_EFFECTS),
            (0x4246, HX_STOMP),
            (0x4253, HX_STOMP_XL),
        ];
        for (product_id, profile) in expected {
            assert_eq!(profile_for(product_id), Some(&profile));
        }
    }

    /// An HX Stomp's inputs, read off HX Edit's own menu on one, both ways;
    /// every other device keeps the generic menu.
    #[test]
    fn an_hx_stomp_names_its_own_inputs() {
        let menu = HX_STOMP.input_menu.expect("a Stomp has its own menu");
        let value = |name: &str| menu.iter().find(|(_, n)| *n == name).map(|(v, _)| *v);
        let name = |value: i64| menu.iter().find(|(v, _)| *v == value).map(|(_, n)| *n);
        assert_eq!(value("Main L/R"), Some(1));
        assert_eq!(value("Return L/R"), Some(4));
        assert_eq!(value("USB 5/6"), Some(6));
        assert_eq!(name(6), Some("USB 5/6"));
        assert_eq!(name(15), None);
        for profile in PROFILES.iter().filter(|p| **p != HX_STOMP) {
            assert_eq!(profile.input_menu, None, "{}", profile.name);
        }
    }

    #[test]
    fn a_helix_floor_has_eleven_assignable_footswitches() {
        assert_eq!(HELIX_FLOOR.switches, 11);
        assert_eq!(HELIX_FLOOR.controls, rpc::ControlLayout::Helix);
    }

    #[test]
    fn hx_effects_uses_four_presets_per_bank() {
        assert_eq!(HX_EFFECTS.slot_label(3), "01D");
        assert_eq!(HX_EFFECTS.slot_label(104), "27A");
        assert_eq!(HX_EFFECTS.parse_slot("27A"), Some(104));
        assert_eq!(HX_EFFECTS.parse_slot("01D"), Some(3));
    }

    #[test]
    fn helix_floor_uses_four_presets_per_bank() {
        assert_eq!(HELIX_FLOOR.slot_label(3), "01D");
        assert_eq!(HELIX_FLOOR.slot_label(4), "02A");
        assert_eq!(HELIX_FLOOR.slot_label(127), "32D");
        assert_eq!(HELIX_FLOOR.parse_slot("01D"), Some(3));
        assert_eq!(HELIX_FLOOR.parse_slot("32D"), Some(127));
    }
}
