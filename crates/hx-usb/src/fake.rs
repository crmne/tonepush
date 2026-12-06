//! A pretend pedal on the far side of a [`Wire`], for tests that need the
//! device to *behave* rather than repeat a recording.
//!
//! A replay transcript checks that a command still sends the same bytes; it
//! cannot say what happens when the device is slow, refuses, or answers
//! something stale, because the recording only ever holds what one real
//! session did. This answers requests from a small model of the device's
//! state instead, so a test can arrange exactly the misbehaviour it is about.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hx_proto::frame::{ChannelHeader, FLAG_HANDSHAKE, MSG_ACK, MSG_DATA, MSG_HELLO};
use hx_proto::msgpack::{Encoder, Value};
use hx_proto::rpc::{key, op, Message, StreamReader};
use hx_proto::{ChannelId, Frame};

use crate::{Error, Result, Session, Wire};

/// An impulse response slot: its name, and the checksum it was uploaded with.
pub type Ir = (String, u64);

pub struct Pedal {
    /// The edit buffer, as the device would serialise it.
    pub buffer: Vec<u8>,
    /// Whether a document write changes the buffer. A pedal that accepts a
    /// write and never applies it is what the read-back has to catch.
    pub applies_writes: bool,
    /// Answer a document write "accepted, completes later" rather than "done".
    pub defers_writes: bool,
    /// What each IR slot holds.
    pub irs: BTreeMap<i64, Ir>,
    /// An upload accepted and not yet written: the slot, and what it will hold.
    pub writing_ir: Option<(i64, Ir)>,
    /// How many more questions about IRs are answered from the old contents
    /// before an accepted upload lands.
    pub ir_delay: usize,
    /// Every request received, as `(channel, transaction, opcode, arguments)`.
    pub requests: Vec<(u16, i64, i64, Value)>,
    /// Transfers waiting for the host to read.
    pub outbox: VecDeque<Vec<u8>>,
    /// Fail every read with this error once the next data frame arrives.
    pub fail_reads_after_data: Option<String>,
    /// Fail every read with this error, now.
    pub failing_reads: Option<String>,
    /// Fail the next send with this error.
    pub fail_next_send: Option<String>,
    /// Data frames received, for telling whether anything reached the wire.
    pub frames_in: usize,
    /// Every transfer received, data or not.
    pub transfers_in: usize,
    /// The channels each bare 0x02 frame came in on, opening or closing a
    /// service, in order.
    pub hellos: Vec<u16>,
    /// Bytes the events channel may have unacknowledged before the pedal
    /// stops sending on it. `None` sends without limit.
    ///
    /// An HX Effects (3.80) stopped after 195 ticks of 21 bytes - 4095 bytes -
    /// whether or not keep-alives were going out, and HX Edit sends an ACK
    /// frame for almost every notification it receives (PROTOCOL.md). This
    /// models that: only ACK and data frames move the window.
    pub events_window: Option<u32>,
    /// Leave the events channel's handshake unanswered, as an HX Effects did
    /// when a session opened while it was still streaming to the previous
    /// one (PROTOCOL.md).
    pub deaf_events: bool,
    /// Data bytes sent on the events channel, after the channel header.
    events_sent: u32,
    /// What the host has acknowledged of them through ACK or data frames.
    events_acked: u32,
    /// Notifications waiting for the window to open.
    events_held: VecDeque<Vec<u8>>,
    /// Stream bytes to send on the events channel, as they are, the moment
    /// its service is opened: what the device has to say first.
    pub events_at_open: Option<Vec<u8>>,
    inbox: BTreeMap<u16, StreamReader>,
    seq: BTreeMap<u16, u16>,
}

impl Pedal {
    pub fn new() -> Arc<Mutex<Pedal>> {
        Arc::new(Mutex::new(Pedal {
            buffer: include_bytes!("../../hx-proto/tests/preset.bin").to_vec(),
            applies_writes: true,
            defers_writes: false,
            irs: BTreeMap::new(),
            writing_ir: None,
            ir_delay: 0,
            requests: Vec::new(),
            outbox: VecDeque::new(),
            fail_reads_after_data: None,
            failing_reads: None,
            fail_next_send: None,
            frames_in: 0,
            transfers_in: 0,
            hellos: Vec::new(),
            events_window: None,
            deaf_events: false,
            events_sent: 0,
            events_acked: 0,
            events_held: VecDeque::new(),
            events_at_open: None,
            inbox: BTreeMap::new(),
            seq: BTreeMap::new(),
        }))
    }

    pub fn opcodes(&self) -> Vec<i64> {
        self.requests
            .iter()
            .map(|(_, _, opcode, _)| *opcode)
            .collect()
    }

    /// The last transaction the host used on a channel.
    pub fn last_txn(&self, channel: ChannelId) -> Option<i64> {
        self.requests
            .iter()
            .rev()
            .find(|(node, ..)| *node == channel.device)
            .map(|(_, txn, ..)| *txn)
    }

    /// Say something unasked, on the events channel.
    pub fn notify(&mut self, event: i64, args: Value) {
        self.reply(
            ChannelId::EVENTS.device,
            &Message::Notification { event, args },
        );
    }

    /// Send `bytes` on the events channel as one frame of stream data, as
    /// they are: for streams the device gets wrong.
    pub fn send_raw_events(&mut self, bytes: &[u8]) {
        let node = ChannelId::EVENTS.device;
        let seq = self.seq.entry(node).or_insert(0);
        let mut payload = Vec::new();
        ChannelHeader {
            seq: *seq,
            msg_type: MSG_DATA,
            ack: 0x1000,
        }
        .encode_into(&mut payload);
        *seq = seq.wrapping_add(1);
        payload.extend_from_slice(bytes);
        let frame = Frame::new(ChannelId::EVENTS.host, node, payload);
        self.outbox.push_back(frame.encode().unwrap());
    }

    fn receive(&mut self, bytes: &[u8]) {
        let Ok(frame) = Frame::decode(bytes) else {
            return;
        };
        let Some((header, rest)) = ChannelHeader::decode(&frame.payload) else {
            return;
        };
        if header.msg_type == MSG_HELLO && rest.is_empty() {
            self.hellos.push(frame.dst);
        }
        if frame.flags == FLAG_HANDSHAKE && header.msg_type == MSG_HELLO {
            if !(self.deaf_events && frame.dst == ChannelId::EVENTS.device) {
                self.answer_hello(frame.dst);
            }
            return;
        }
        if frame.dst == ChannelId::EVENTS.device
            && (header.msg_type & MSG_ACK != 0 || header.has_data())
        {
            // Acknowledgements are cumulative: an older one (a stale or
            // handshake header) must not move the window back.
            let acked = header.ack.wrapping_sub(0x1000);
            if (acked.wrapping_sub(self.events_acked) as i32) > 0 {
                self.events_acked = acked;
            }
            self.release_events();
        }
        if !header.has_data() || rest.is_empty() {
            return;
        }
        self.frames_in += 1;
        if let Some(why) = self.fail_reads_after_data.take() {
            self.failing_reads = Some(why);
        }
        let node = frame.dst;
        if node == ChannelId::EVENTS.device {
            if let Some(bytes) = self.events_at_open.take() {
                self.send_raw_events(&bytes);
            }
        }
        let reader = self.inbox.entry(node).or_default();
        reader.push(rest);
        let messages = reader.take_messages().unwrap_or_default();
        for message in messages {
            if let Ok(Message::Request { txn, opcode, args }) =
                Message::try_from_value(message.body)
            {
                self.requests.push((node, txn, opcode, args.clone()));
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

    /// One question about IRs has been asked: an accepted upload comes one
    /// step closer to landing.
    fn ir_tick(&mut self) {
        if self.writing_ir.is_none() {
            return;
        }
        if self.ir_delay == 0 {
            let (slot, ir) = self.writing_ir.take().unwrap();
            self.irs.insert(slot, ir);
        } else {
            self.ir_delay -= 1;
        }
    }

    fn answer(&mut self, opcode: i64, args: &Value) -> (i64, Value) {
        let number = |k| args.get(k).and_then(Value::as_i64).unwrap_or_default();
        match opcode {
            op::PRESET_INFO => (
                0,
                hx_proto::msgmap! {
                    key::SETLIST => Value::Int(0),
                    key::PRESET_INDEX => Value::Int(0),
                    key::NAME => Value::Str("Test".into()),
                },
            ),
            op::READ_PRESET => (0, Value::Bin(self.buffer.clone(), 2)),
            op::WRITE_PRESET => {
                if self.applies_writes {
                    if let Some(document) = args.get(key::DOCUMENT).and_then(Value::as_raw) {
                        self.buffer = document.to_vec();
                    }
                }
                (i64::from(self.defers_writes), Value::Nil)
            }
            op::LIST_IRS => {
                self.ir_tick();
                if self.irs.is_empty() {
                    return (0, Value::Nil);
                }
                let listed = self
                    .irs
                    .iter()
                    .map(|(slot, (name, _))| {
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
                let sum = args
                    .get(key::IR_CHECKSUM)
                    .and_then(Value::as_i64)
                    .unwrap_or_default() as u64;
                self.writing_ir = Some((
                    number(key::IR_SLOT),
                    (name.unwrap_or_default().to_owned(), sum),
                ));
                (1, Value::Nil)
            }
            op::IR_DESCRIPTOR => match self.irs.get(&number(key::IR_SLOT)) {
                Some((name, sum)) => (
                    0,
                    hx_proto::msgmap! {
                        key::IR_SLOT => Value::Int(number(key::IR_SLOT)),
                        key::IR_CHECKSUM => Value::UInt(*sum),
                        key::NAME => Value::Str(name.clone()),
                    },
                ),
                // What an HX Stomp answers for an empty slot: a descriptor
                // with an empty name, not the absence of one.
                None => (
                    0,
                    hx_proto::msgmap! {
                        key::IR_SLOT => Value::Int(number(key::IR_SLOT)),
                        key::IR_CHECKSUM => Value::UInt(0),
                        key::NAME => Value::Str(String::new()),
                    },
                ),
            },
            op::IR_SAMPLES => {
                // A recognisable impulse: its checksum as the first sample.
                let sum = self
                    .irs
                    .get(&number(key::IR_SLOT))
                    .map_or(0, |(_, sum)| *sum);
                let mut bytes = (sum as f32).to_le_bytes().to_vec();
                bytes.resize(2048 * 4, 0);
                (0, Value::Bin(bytes, 2))
            }
            op::CLEAR_IR => {
                self.irs.remove(&number(key::IR_SLOT));
                (0, Value::Nil)
            }
            _ => (0, Value::Nil),
        }
    }

    /// Send held notifications the window now has room for.
    fn release_events(&mut self) {
        while let Some(frame) = self.events_held.pop_front() {
            if !self.events_fit(&frame) {
                self.events_held.push_front(frame);
                return;
            }
            self.send_event(frame);
        }
    }

    /// Stream bytes in an encoded events frame: payload after the frame and
    /// channel headers.
    fn event_bytes(frame: &[u8]) -> u32 {
        Frame::decode(frame).map_or(0, |f| (f.payload.len() - ChannelHeader::SIZE) as u32)
    }

    /// Whether sending `frame` keeps the unacknowledged bytes within the
    /// window. Always true without one.
    fn events_fit(&self, frame: &[u8]) -> bool {
        self.events_window.is_none_or(|window| {
            self.events_sent.wrapping_sub(self.events_acked) + Self::event_bytes(frame) <= window
        })
    }

    /// Put an events frame on the wire and count its bytes as unacknowledged.
    fn send_event(&mut self, frame: Vec<u8>) {
        self.events_sent = self.events_sent.wrapping_add(Self::event_bytes(&frame));
        self.outbox.push_back(frame);
    }

    /// Answer a channel handshake the way the device does: sequence 0, type
    /// hello, the capability bytes it sends back.
    fn answer_hello(&mut self, node: u16) {
        let mut payload = Vec::new();
        ChannelHeader {
            seq: 0,
            msg_type: MSG_HELLO,
            ack: 0x0100_0100,
        }
        .encode_into(&mut payload);
        payload.extend_from_slice(&[0x00, 0x02, 0x00, 0x00]);
        let mut frame = Frame::new(host_of(node), node, payload);
        frame.flags = FLAG_HANDSHAKE;
        self.outbox.push_back(frame.encode().unwrap());
    }

    /// Queue one message for the host, on the channel `node` names.
    fn reply(&mut self, node: u16, message: &Message) {
        let body = Encoder::encode(&message.to_value());
        let seq = self.seq.entry(node).or_insert(0);
        let mut payload = Vec::new();
        ChannelHeader {
            seq: *seq,
            msg_type: MSG_DATA,
            ack: 0x1000,
        }
        .encode_into(&mut payload);
        *seq = seq.wrapping_add(1);
        payload.extend_from_slice(&0u16.to_le_bytes());
        payload.extend_from_slice(&0u16.to_le_bytes());
        payload.extend_from_slice(&(body.len() as u32).to_le_bytes());
        payload.extend_from_slice(&body);
        let frame = Frame::new(host_of(node), node, payload).encode().unwrap();
        if node != ChannelId::EVENTS.device {
            self.outbox.push_back(frame);
        } else if self.events_held.is_empty() && self.events_fit(&frame) {
            self.send_event(frame);
        } else {
            self.events_held.push_back(frame);
        }
    }
}

/// The host node that talks to device node `node`.
fn host_of(node: u16) -> u16 {
    ChannelId::ALL
        .iter()
        .find(|channel| channel.device == node)
        .map_or(0, |channel| channel.host)
}

/// The USB cable, as far as the session can tell.
pub struct Cable(pub Arc<Mutex<Pedal>>);

impl Cable {
    fn pedal(&self) -> MutexGuard<'_, Pedal> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Wire for Cable {
    fn send(&mut self, bytes: &[u8]) -> Result<()> {
        let mut pedal = self.pedal();
        if let Some(why) = pedal.fail_next_send.take() {
            return Err(Error::Usb(why));
        }
        pedal.transfers_in += 1;
        pedal.receive(bytes);
        Ok(())
    }

    fn recv(&mut self, _timeout: Duration) -> Result<Vec<u8>> {
        let mut pedal = self.pedal();
        if let Some(why) = &pedal.failing_reads {
            return Err(Error::Usb(why.clone()));
        }
        pedal
            .outbox
            .pop_front()
            .ok_or_else(|| Error::Usb("read timed out".into()))
    }
}

/// A session with `pedal` on the other end of the cable.
pub fn session(pedal: &Arc<Mutex<Pedal>>) -> Session {
    session_as(pedal, hx_proto::HX_STOMP)
}

/// A session with the pretend pedal answering as another device.
pub fn session_as(pedal: &Arc<Mutex<Pedal>>, profile: hx_proto::DeviceProfile) -> Session {
    Session::replaying(Box::new(Cable(pedal.clone())), profile).expect("the pretend pedal answers")
}
