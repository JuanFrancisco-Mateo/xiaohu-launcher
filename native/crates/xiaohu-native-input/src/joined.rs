//! Xbox pads and PlayStation pads as one: which of them gives what the game reads, and whose motors turn.
//!
//! A PlayStation pad may be there twice, once as itself and once as the Xbox pad a remapping program makes of it. Its presses therefore wait
//! a moment beside a Windows pad, so that a press the program turned into another one counts once. Beside a Windows pad that says it is a real one
//! ([`is_its_own`]) they do so only until it has shown that it repeats none of them.

use std::collections::VecDeque;

use crate::feedback::Motors;
use crate::pad::{LastInput, PADS, PadState, merged, with_keys};
use crate::playstation;

/// How long a press of a PlayStation pad waits for a remapping program's press of the same finger, in microseconds: one frame at 60 a second.
const WAIT: u64 = 12_000;
/// How long after a Windows pad's press a PlayStation pad's still is the same finger's.
const OVERLAP: u64 = 16_000;

/// So many presses in a row that no Windows pad repeated: none of them is made of the PlayStation pad.
const UNREPEATED: u8 = 3;

/// Whether these ids are of a pad somebody can hold. Steam Input and DS4Windows, which make an Xbox pad of a PlayStation's, make an Xbox 360 pad
/// (`028e`) or one of Steam's own; a real one of those is not to be told from them. Other programs can take any ids, so this alone is no proof.
/// `02ff` is what Windows' own Xbox pad driver says for all pads it drives, other makers' too.
pub(crate) fn is_its_own(vendor: u16, product: u16) -> bool {
    match vendor {
        0x045E => matches!(
            product,
            0x02D1 | 0x02DD | 0x02E0 | 0x02E3 | 0x02EA | 0x02FD | 0x02FF | 0x0B00 | 0x0B05 | 0x0B0A | 0x0B0C | 0x0B12 | 0x0B13 | 0x0B20..=0x0B22
        ),
        0 | 0x28DE => false,
        _ => true,
    }
}

/// A virtual Xbox pad may translate A to B or to a trigger. Keep
/// recent host edges even before the first HID report. A steady pedal or
/// stick is not evidence of a remap.
#[derive(Default)]
struct HostOverlap {
    previous: Option<PadState>,
    rest: [f32; 2],
    /// When something was pressed last, and whether that was in the reading before this one, however long ago that is.
    edge: Option<u64>,
    fresh: bool,
}

impl HostOverlap {
    fn recent(&self, now: u64) -> bool {
        self.fresh || self.edge.is_some_and(|at| now.saturating_sub(at) <= OVERLAP)
    }

    fn sample(&mut self, pad: PadState, now: u64) -> bool {
        let previous = self.previous.replace(pad);
        // The first reading establishes the resting level (some pedals
        // report 1.0 at rest). Ignore jitter below the activity threshold.
        if previous.is_none() {
            self.rest = [pad.left_trigger, pad.right_trigger];
        }
        let trigger = |old: f32, new: f32| (new - old).abs() > 0.25 || (old <= 0.25 && new > 0.25);
        let pressed = pad.buttons & !previous.unwrap_or_default().buttons != 0
            || previous.is_some_and(|old| {
                trigger(old.left_trigger, pad.left_trigger) || trigger(old.right_trigger, pad.right_trigger)
            });
        self.fresh = pressed;
        if pressed {
            self.edge = Some(now);
        }
        pressed
    }

    fn held(&self, pad: PadState) -> bool {
        pad.buttons != 0
            || pad.left_trigger - self.rest[0] > 0.25
            || pad.right_trigger - self.rest[1] > 0.25
    }
}

/// Wait ([`WAIT`]) for a host translation of a new
/// button or trigger press. A rejected edge cannot reappear until release.
/// Accepted holds track the live value. Sticks never enter this filter.
#[derive(Default)]
struct HidPresses {
    down: u32,
    held: u32,
    /// The presses that wait, the oldest first, and since when.
    pending: VecDeque<(u64, u32)>,
    tap: u32,
    peaks: [f32; 2],
    output: [f32; 2],
}

impl HidPresses {
    // The two bits above the GameInput buttons track trigger edges.
    const L2: u32 = 1 << 14;
    const R2: u32 = 1 << 15;

    fn waiting(&self) -> u32 {
        self.pending.iter().fold(0, |all, (_, bits)| all | bits)
    }

    fn forget(&mut self, bits: u32) {
        for (_, waiting) in &mut self.pending {
            *waiting &= !bits;
        }
    }

    fn host_owns_trigger(&self) -> bool {
        self.down & (Self::L2 | Self::R2) & !(self.held | self.waiting()) != 0
    }

    /// Whether a press came through that waited beside a Windows pad, which did not repeat it.
    fn sample(&mut self, pad: &mut PadState, host: bool, overlap: bool, now: u64) -> bool {
        let down = pad.buttons
            | if pad.left_trigger > 0.0 { Self::L2 } else { 0 }
            | if pad.right_trigger > 0.0 { Self::R2 } else { 0 };
        let previous = std::mem::replace(&mut self.down, down);
        let rising = down & !previous;
        // Slow squeezes can spend several readings below the activity threshold
        // before a remapper fires. Start the same wait at the first
        // active sample. Never revive a press already claimed by the host.
        let mut activated = 0;
        if host {
            for (i, (bit, level)) in [(Self::L2, pad.left_trigger), (Self::R2, pad.right_trigger)].into_iter().enumerate() {
                if level > 0.25 && self.peaks[i] <= 0.25 {
                    activated |= bit;
                }
            }
            activated &= previous & (self.held | self.waiting());
            self.held &= !activated;
            self.forget(activated);
        }
        if overlap {
            self.pending.clear();
        }
        let mut ready = 0;
        while let Some(&(at, bits)) = self.pending.front()
            // A button's second press needs a reading of its own.
            && ready & bits == 0
            && now.saturating_sub(at) >= WAIT
        {
            ready |= bits;
            self.pending.pop_front();
        }
        let unrepeated = host && ready != 0;
        let waiting = self.waiting();
        if !overlap && rising | activated != 0 {
            self.pending.push_back((now, rising | activated));
        }
        self.held = (self.held | (ready & previous)) & down;
        if !host {
            // Flush on disconnect, except where a second press needs
            // an intervening up reading after a released tap.
            let flush = !(self.tap | (ready & rising));
            self.held |= down & flush;
            ready |= waiting & flush;
            self.forget(flush);
        }
        self.tap = ready & !self.held;
        pad.buttons = (self.held | self.tap) & !(Self::L2 | Self::R2);
        let triggers = [(Self::L2, &mut pad.left_trigger), (Self::R2, &mut pad.right_trigger)];
        for (i, (bit, level)) in triggers.into_iter().enumerate() {
            let last = self.peaks[i];
            self.peaks[i] = if rising & bit != 0 { *level } else { last.max(*level) };
            // Publish the pending peak once even if a fast release is
            // still partway down. Subsequent held samples stay live.
            if ready & self.held & bit != 0 {
                *level = self.peaks[i];
            } else if self.held & bit == 0 {
                *level = if self.tap & bit != 0 {
                    last
                } else if previous & down & self.waiting() & bit != 0 {
                    // Do not insert a false release while checking a slow squeeze.
                    self.output[i]
                } else {
                    0.0
                };
            }
            self.output[i] = if self.tap & bit == 0 { *level } else { 0.0 };
        }
        unrepeated
    }
}

/// The PlayStation pads beside the Windows pads.
#[derive(Default)]
pub(crate) struct AutoHid {
    /// Those there are, by their numbers.
    presses: Vec<(u64, HidPresses)>,
    slots: [HostOverlap; PADS],
    /// Last active host for rumble, or None for the reporting HID pad.
    host: Option<usize>,
    /// The PlayStation pad played with last, if there are several.
    lead: Option<u64>,
    /// By place: the Windows pad says it is a real one ([`is_its_own`]). To be set before each reading.
    pub(crate) own: [bool; PADS],
    /// The places with a pad at the last reading, and how many presses in a row none of them repeated since.
    there: [bool; PADS],
    unrepeated: u8,
}

impl AutoHid {
    /// What the PlayStation pads read (`reports`, by pad) beside the Windows pads `pads` at `now` (microseconds).
    pub(crate) fn sample(
        &mut self,
        mode: playstation::Mode,
        pads: &[Option<PadState>; PADS],
        now: u64,
        reports: &mut Vec<(u64, PadState)>,
        read: impl FnOnce(&mut Vec<(u64, PadState)>),
    ) {
        reports.clear();
        if mode != playstation::Mode::Off {
            read(reports);
        }
        if mode == playstation::Mode::Auto {
            self.route(pads, reports, now);
        } else {
            *self = Self { lead: self.lead, own: self.own, ..Self::default() };
        }
        self.follow(reports);
    }

    /// Of several PlayStation pads the one that is played with: it keeps that for as long as a hand is on it.
    fn follow(&mut self, reports: &[(u64, PadState)]) {
        let lead = reports.iter().find(|(id, _)| Some(*id) == self.lead);
        if lead.is_some_and(|(_, pad)| played(pad)) {
            return;
        }
        let there = lead.map(|&(id, _)| id);
        self.lead = reports.iter().find(|(_, pad)| played(pad)).map(|&(id, _)| id).or(there);
    }

    fn route(&mut self, pads: &[Option<PadState>; PADS], reports: &mut [(u64, PadState)], now: u64) {
        self.presses.retain(|(known, _)| reports.iter().any(|(id, _)| id == known));
        let new: Vec<u64> = reports.iter().map(|&(id, _)| id).filter(|id| !self.presses.iter().any(|(known, _)| known == id)).collect();
        self.presses.extend(new.iter().map(|&id| (id, HidPresses::default())));
        let there = pads.each_ref().map(Option::is_some);
        let real = there.iter().zip(&self.own).all(|(there, own)| !there || *own);
        if there != self.there || !new.is_empty() || !real {
            self.unrepeated = 0;
        }
        self.there = there;
        let mut overlap = false;
        let mut held = false;
        let mut pressed = None;
        let mut moved = None;
        for (index, (slot, pad)) in self.slots.iter_mut().zip(pads).enumerate() {
            let Some(pad) = *pad else {
                *slot = HostOverlap::default();
                if self.host == Some(index) {
                    self.host = None;
                }
                continue;
            };
            if pad.pressed() && !slot.previous.is_some_and(|old| old.pressed()) {
                moved = Some(index);
            }
            overlap |= slot.recent(now);
            if slot.sample(pad, now) {
                overlap = true;
                pressed = Some(index);
            } else if !new.is_empty() && slot.held(pad) {
                // Discovery and recovery can miss the host edge entirely.
                // Only disqualify controls already down on that first report.
                held = true;
                pressed = Some(index);
            }
        }
        self.host = pressed.or(moved).or(self.host);
        // A Windows pad that repeats nothing is another pad: neither waits for the other.
        let apart = self.unrepeated >= UNREPEATED;
        for (id, hid) in reports.iter_mut() {
            let id = *id;
            let Some((_, presses)) = self.presses.iter_mut().find(|(known, _)| *known == id) else { continue };
            let overlap = !apart && (overlap || held && new.contains(&id));
            if apart {
                *presses = HidPresses::default();
            } else {
                if overlap && !presses.pending.is_empty() {
                    self.unrepeated = 0;
                }
                if presses.sample(hid, there.contains(&true), overlap, now) && real {
                    self.unrepeated = self.unrepeated.saturating_add(1);
                }
            }
            if pressed.is_none()
                && !presses.host_owns_trigger()
                && (hid.buttons != 0 || (!overlap && hid.pressed()))
            {
                self.host = None;
            }
        }
    }
}

/// Whether somebody plays with a pad: a button, a trigger pulled at all, or a stick past half way. A worn stick that rests off its middle is no use.
fn played(pad: &PadState) -> bool {
    pad.buttons != 0
        || pad.left_trigger > 0.1
        || pad.right_trigger > 0.1
        || [pad.left_x, pad.left_y, pad.right_x, pad.right_y].iter().any(|axis| axis.abs() > 0.5)
}

/// The one pad all PlayStation pads make; `None` without one.
pub(crate) fn hids_input(reports: &[(u64, PadState)]) -> Option<PadState> {
    match reports {
        [] => None,
        [(_, pad)] => Some(*pad),
        _ => Some(merged(&reports.iter().map(|&(_, pad)| Some(pad)).collect::<Vec<_>>())),
    }
}

/// Which pads a hand is on. An axis past [`Hands::HELD`] is held there; short of that worn sticks rest, and one that lies off its middle would keep
/// the keyboard and the mouse out for good.
#[derive(Default)]
pub(crate) struct Hands(Vec<(MotorTarget, [f32; 6], [f32; 6])>);

/// What [`Hands`] says of a pad.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Hand {
    /// Something is pressed, pushed far, or moves: the player uses it now.
    pub(crate) uses: bool,
    /// Or it is held lightly, off where it was when the pad came.
    pub(crate) holds: bool,
}

impl Hands {
    const OFF_REST: f32 = 0.25;
    const HELD: f32 = 0.5;
    /// An axis' rest has this much play either way and is pulled along past it, which is movement: noise back and forth in twice this stops
    /// counting, and a slow push counts at each step.
    const MOVE: f32 = 0.05;

    /// To be asked once per reading; a pad's first is its rest.
    pub(crate) fn on(&mut self, which: MotorTarget, pad: &PadState) -> Hand {
        let axes = [pad.left_trigger, pad.right_trigger, pad.left_x, pad.left_y, pad.right_x, pad.right_y];
        let known = self.0.iter().position(|(known, ..)| *known == which).unwrap_or_else(|| {
            self.0.push((which, axes, axes));
            self.0.len() - 1
        });
        let (_, first, rest) = &mut self.0[known];
        let pressed = pad.buttons != 0;
        let mut hand = Hand { uses: pressed, holds: pressed };
        for ((axis, first), rest) in axes.into_iter().zip(first).zip(rest) {
            let pulled = rest.clamp(axis - Self::MOVE, axis + Self::MOVE);
            let moved = pulled != *rest;
            *rest = pulled;
            let (held, off) = (axis.abs() > Self::HELD, axis.abs() > Self::OFF_REST);
            hand.uses |= held || off && moved;
            hand.holds |= held || off && (axis - *first).abs() > Self::MOVE;
        }
        hand
    }

    /// Only these are there now.
    pub(crate) fn keep(&mut self, there: impl Fn(MotorTarget) -> bool) {
        self.0.retain(|(which, ..)| there(*which));
    }
}

/// The one pad `pads` and the PlayStation pad `hid` make.
pub(crate) fn joined_input(mode: playstation::Mode, pads: &[Option<PadState>; PADS], hid: Option<PadState>) -> PadState {
    let physical = merged(pads);
    match (mode, hid) {
        (_, None) => physical,
        (playstation::Mode::Auto, Some(ps)) => merged(&[Some(physical), Some(ps)]),
        (_, Some(ps)) => with_keys(physical, &ps),
    }
}

/// Whether one of the pads has something pressed.
#[cfg(test)]
fn any_pressed(pads: &[Option<PadState>; PADS]) -> bool {
    pads.iter().flatten().any(PadState::pressed)
}

/// Select both state and activity. An idle HID pad still owns input in
/// Native mode, so a virtual counterpart cannot take over the menu cursor.
/// `active`: a Windows pad has something pressed.
pub(crate) fn select_host_pads(
    mode: playstation::Mode,
    pads: &mut [Option<PadState>; PADS],
    active: bool,
    hid: Option<PadState>,
    nintendo: &[bool; PADS],
) -> Option<LastInput> {
    let native = mode == playstation::Mode::Native && hid.is_some();
    if native {
        pads.fill(None);
    }
    if hid.is_some_and(|pad| pad.pressed()) {
        return Some(LastInput::PlayStationPad);
    }
    if active && !native {
        let nintendo = pads
            .iter()
            .zip(nintendo)
            .any(|(pad, &nintendo)| nintendo && pad.as_ref().is_some_and(|pad| pad.pressed()));
        return Some(if nintendo { LastInput::NintendoPad } else { LastInput::Pad });
    }
    None
}

/// A pad whose motors turn: a Windows pad by its place, a PlayStation pad by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MotorTarget {
    Host(usize),
    Hid(u64),
}

impl AutoHid {
    pub(crate) fn motor_targets(
        &self,
        mode: playstation::Mode,
        pads: &[Option<PadState>; PADS],
        reports: &[(u64, PadState)],
        targets: &mut Vec<MotorTarget>,
    ) {
        use playstation::Mode;
        targets.clear();
        if mode == Mode::Auto {
            // Do not also vibrate a second HID pad that lies there, an idle
            // host or the virtual counterpart.
            if let Some(slot) = self.host {
                targets.push(MotorTarget::Host(slot));
            } else if let Some(id) = self.lead.or(reports.first().map(|&(id, _)| id)) {
                targets.push(MotorTarget::Hid(id));
            } else if let Some(slot) = pads.iter().position(Option::is_some) {
                targets.push(MotorTarget::Host(slot));
            }
            return;
        }
        if mode != Mode::Native || reports.is_empty() {
            targets.extend((0..PADS).map(MotorTarget::Host));
        }
        targets.extend(reports.iter().map(|&(id, _)| id).filter(|&id| self.lead.is_none_or(|lead| lead == id)).map(MotorTarget::Hid));
    }
}

/// Tells the pads what their motors do, by `send`: those of `previous` that are not in `current` stop, before any other starts.
pub(crate) fn motor_updates(
    previous: &[MotorTarget],
    current: &[MotorTarget],
    wanted: Motors,
    mut send: impl FnMut(MotorTarget, Motors),
) {
    for &target in previous.iter().filter(|target| !current.contains(target)) {
        send(target, Motors::NONE);
    }
    for &target in current {
        send(target, wanted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feedback::Feedback;
    use crate::pad::{A, B, X, Y};
    use crate::playstation::Mode;

    /// The pads looked at every 8 ms.
    #[derive(Default)]
    struct Clocked {
        auto: AutoHid,
        now: u64,
    }

    impl Clocked {
        fn sample(
            &mut self,
            mode: Mode,
            pads: &[Option<PadState>; PADS],
            read: impl FnOnce(&mut Vec<(u64, PadState)>),
        ) -> Vec<(u64, PadState)> {
            self.now += 8_000;
            let mut reports = Vec::new();
            self.auto.sample(mode, pads, self.now, &mut reports, read);
            reports
        }
    }

    impl std::ops::Deref for Clocked {
        type Target = AutoHid;
        fn deref(&self) -> &AutoHid {
            &self.auto
        }
    }

    fn pad(buttons: u32) -> PadState {
        PadState { buttons, ..Default::default() }
    }

    fn poll(auto: &mut Clocked, host: Option<PadState>, hid: Option<(u64, PadState)>) -> Option<PadState> {
        let mut pads = [None; PADS];
        pads[PADS - 1] = host;
        let reports = auto.sample(Mode::Auto, &pads, |out| out.extend(hid));
        reports.first().map(|&(_, state)| state)
    }

    #[test]
    fn playstation_pads_are_left_alone_only_when_switched_off() {
        let mut auto = Clocked::default();
        let mut pads = [None; PADS];
        pads[PADS - 1] = Some(PadState::default());
        for (mode, wanted) in [(Mode::Off, false), (Mode::Auto, true), (Mode::Both, true), (Mode::Native, true)] {
            let mut read = false;
            auto.sample(mode, &pads, |_| read = true);
            assert_eq!(read, wanted, "{mode:?}");
        }
    }

    #[test]
    fn late_host_translation_cancels_a_released_tap() {
        let mut auto = Clocked::default();
        let mut seen = Vec::new();
        for (host, hid) in [(0, A), (0, 0), (B, 0), (0, 0)] {
            let routed = poll(&mut auto, Some(pad(host)), Some((1, pad(hid))));
            seen.push(host | routed.unwrap_or_default().buttons);
        }
        assert_eq!(seen, [0, 0, B, 0]);
    }

    #[test]
    fn host_press_before_the_first_report_still_counts() {
        for gap in 0..=1 {
            let mut auto = Clocked::default();
            poll(&mut auto, Some(pad(B)), None);
            for _ in 0..gap {
                poll(&mut auto, Some(pad(0)), None);
            }
            for hid in [A, 0, 0, 0] {
                let routed = poll(&mut auto, Some(pad(0)), Some((1, pad(hid))));
                assert_eq!(routed.unwrap_or_default().buttons, 0);
            }
        }
    }

    #[test]
    fn host_trigger_press_can_be_a_remap() {
        let mut auto = Clocked::default();
        for (rt, hid) in [(0.0, 0), (0.0, A), (1.0, A), (1.0, A), (0.0, A), (0.0, 0)] {
            let host = PadState { right_trigger: rt, ..pad(0) };
            let routed = poll(&mut auto, Some(host), Some((1, pad(hid))));
            assert_eq!(routed.unwrap_or_default().buttons, 0);
        }
    }

    #[test]
    fn remapped_trigger_stays_with_host_until_physical_release() {
        for skew in -2..=2 {
            let mut auto = Clocked::default();
            let mut pads = [None; PADS];
            let mut targets = Vec::new();
            for tick in 0..12 {
                let host = if (3 + skew..9).contains(&tick) { B } else { 0 };
                pads[2] = Some(pad(host));
                let rt = if (3..10).contains(&tick) { 0.8 } else { 0.0 };
                let hid = PadState { right_trigger: rt, ..pad(0) };
                let reports = auto.sample(Mode::Auto, &pads, |out| out.push((1, hid)));
                assert_eq!(reports.len(), 1);
                let input = joined_input(Mode::Auto, &pads, Some(reports[0].1));
                assert_eq!(input, pad(host), "skew {skew}, tick {tick}");
                auto.motor_targets(Mode::Auto, &pads, &reports, &mut targets);
                if host == B {
                    assert_eq!(targets, [MotorTarget::Host(2)], "skew {skew}, tick {tick}");
                }
            }
        }
    }

    #[test]
    fn held_remap_keeps_rumble_past_the_overlap_window() {
        let mut auto = Clocked::default();
        let stick = PadState { right_x: 0.7, ..pad(0) };
        let hid = PadState { right_trigger: 1.0, ..stick };
        for tick in 0..6 {
            assert_eq!(poll(&mut auto, Some(pad(B)), Some((1, hid))), Some(stick));
            assert_eq!(auto.host, Some(PADS - 1), "tick {tick}");
        }
        assert_eq!(poll(&mut auto, Some(pad(0)), Some((1, stick))), Some(stick));
        assert_eq!(auto.host, None);
    }

    #[test]
    fn gradual_squeeze_yields_to_a_remap_near_the_activity_threshold() {
        for delay in 0..=2 {
            let mut auto = Clocked::default();
            for (tick, rt) in [0.05, 0.15, 0.30, 0.60, 0.90, 1.0, 0.50, 0.0].into_iter().enumerate() {
                let host = if (2 + delay..6).contains(&tick) { B } else { 0 };
                let hid = PadState { right_trigger: rt, ..pad(0) };
                let routed = poll(&mut auto, Some(pad(host)), Some((1, hid))).unwrap();
                assert_eq!(routed.right_trigger, 0.0, "delay {delay}, tick {tick}");
                if tick >= 2 + delay {
                    assert_eq!(auto.host, Some(PADS - 1));
                }
            }
        }
    }

    #[test]
    fn accepted_trigger_keeps_a_peak_even_before_full_release() {
        for lead in 0..=5 {
            for fall in [0.0, 0.05, 0.3, 0.75] {
                let mut auto = Clocked::default();
                let host = Some(pad(0));
                let mut sample = |rt| {
                    let hid = PadState { right_trigger: rt, ..pad(0) };
                    poll(&mut auto, host, Some((1, hid))).unwrap().right_trigger
                };
                for _ in 0..lead {
                    sample(0.05);
                }
                let seen = [1.0, fall, fall, fall, 0.0].map(sample);
                assert_eq!(seen[2..], [1.0, fall, 0.0], "lead {lead}, fall {fall}");
            }
        }
    }

    #[test]
    fn rapid_trigger_taps_keep_the_release_between_distinct_peaks() {
        let mut auto = Clocked::default();
        let seen = [0.9, 0.0, 0.4, 0.35, 0.0].map(|rt| {
            let hid = PadState { right_trigger: rt, ..pad(0) };
            poll(&mut auto, Some(pad(0)), Some((1, hid))).unwrap().right_trigger
        });
        assert_eq!(seen, [0.0, 0.0, 0.9, 0.0, 0.4]);
    }

    #[test]
    fn independent_squeeze_rearms_once_and_tracks_the_live_hold() {
        let mut auto = Clocked::default();
        let seen = [0.1, 0.2, 0.2, 0.4, 0.6, 0.8, 0.1, 0.9, 0.0].map(|rt| {
            let hid = PadState { right_trigger: rt, ..pad(0) };
            poll(&mut auto, Some(pad(0)), Some((1, hid))).unwrap().right_trigger
        });
        assert_eq!(seen, [0.0, 0.0, 0.2, 0.2, 0.2, 0.8, 0.1, 0.9, 0.0]);
    }

    #[test]
    fn quick_trigger_release_replays_peak_without_carrying_it_into_the_next_tap() {
        let mut auto = Clocked::default();
        let seen = [1.0, 0.05, 0.0, 0.3, 0.0, 0.0].map(|lt| {
            let hid = PadState { left_trigger: lt, ..pad(0) };
            poll(&mut auto, Some(pad(0)), Some((1, hid))).unwrap().left_trigger
        });
        assert_eq!(seen, [0.0, 0.0, 1.0, 0.0, 0.0, 0.3]);
    }

    #[test]
    fn independent_triggers_keep_live_levels_and_short_taps() {
        let mut auto = Clocked::default();
        let wheel = Some(PadState { left_trigger: 1.0, ..pad(0) });
        for (lt, rt, expected_lt, expected_rt) in [
            (0.1, 0.6, 0.0, 0.0),
            (0.4, 0.0, 0.0, 0.0),
            (0.7, 0.2, 0.0, 0.6), // LT crossed the activity threshold last poll.
            (0.3, 0.0, 0.7, 0.0), // First accepted LT sample retains its peak.
            (0.0, 0.0, 0.0, 0.2),
        ] {
            let hid = PadState { left_trigger: lt, right_trigger: rt, ..pad(0) };
            let routed = poll(&mut auto, wheel, Some((1, hid))).unwrap();
            assert_eq!((routed.left_trigger, routed.right_trigger), (expected_lt, expected_rt));
        }
        let lone = PadState { left_trigger: 0.1, right_trigger: 0.9, ..pad(A) };
        assert_eq!(poll(&mut auto, None, Some((2, lone))), Some(lone));
    }

    #[test]
    fn already_held_host_owns_first_report_after_discovery_or_silence() {
        for recovering in [true, false] {
            let mut auto = Clocked::default();
            if recovering {
                poll(&mut auto, Some(pad(0)), Some((1, pad(0))));
            }
            for _ in 0..3 {
                poll(&mut auto, Some(pad(B)), None);
            }
            let seen = [B, B, B, 0, 0, 0].map(|host| {
                poll(&mut auto, Some(pad(host)), Some((1, pad(A)))).unwrap().buttons
            });
            assert_eq!(seen, [0; 6], "recovering {recovering}");
            poll(&mut auto, Some(pad(0)), Some((1, pad(0))));
            for buttons in [0, 0, A] {
                assert_eq!(poll(&mut auto, Some(pad(0)), Some((1, pad(A)))), Some(pad(buttons)));
            }
        }
    }

    #[test]
    fn known_host_trigger_hold_only_blocks_controls_down_at_discovery() {
        let mut auto = Clocked::default();
        let host = Some(PadState { right_trigger: 0.8, ..pad(0) });
        poll(&mut auto, Some(pad(0)), None);
        for _ in 0..3 {
            poll(&mut auto, host, None);
        }
        let seen = [A, A | X, A | X, A | X].map(|buttons| {
            poll(&mut auto, host, Some((1, pad(buttons)))).unwrap().buttons
        });
        assert_eq!(seen, [0, 0, 0, X]);
    }

    #[test]
    fn unplugging_host_between_two_taps_keeps_the_release() {
        let mut auto = Clocked::default();
        let seen = [(true, A), (true, 0), (false, A), (false, 0), (false, 0), (false, 0)]
            .map(|(connected, hid)| {
                poll(&mut auto, connected.then(|| pad(0)), Some((1, pad(hid)))).unwrap().buttons
            });
        assert_eq!(seen, [0, 0, A, 0, A, 0]);
    }

    #[test]
    fn auto_keeps_the_stronger_stick_pair() {
        let center = 1.0 / 255.0;
        let mut auto = Clocked::default();
        for (lx, buttons) in [(0.6, A), (0.2, 0)] {
            let host = PadState { left_x: lx, ..pad(0) };
            let hid = PadState { left_x: center, left_y: -center, ..pad(buttons) };
            for _ in 0..3 {
                let routed = poll(&mut auto, Some(host), Some((1, hid)));
                let input = joined_input(Mode::Auto, &[Some(host); PADS], routed);
                assert_eq!((input.left_x, input.left_y), (lx, 0.0));
            }
        }
    }

    #[test]
    fn unplugging_host_flushes_a_short_tap_once() {
        let mut auto = Clocked::default();
        let seen = [(Some(pad(0)), A), (None, 0), (None, 0), (None, 0)].map(|(host, hid)| {
            poll(&mut auto, host, Some((1, pad(hid)))).unwrap_or_default().buttons
        });
        assert_eq!(seen, [0, A, 0, 0]);
    }

    fn updates(old: &[MotorTarget], new: &[MotorTarget], wanted: Motors) -> Vec<(MotorTarget, Motors)> {
        let mut out = Vec::new();
        motor_updates(old, new, wanted, |target, command| out.push((target, command)));
        out
    }

    #[test]
    fn auto_hid_takeover_stops_host_instead_of_duplicating_rumble() {
        use MotorTarget::{Hid, Host};
        let running = Feedback::default().motors(12, 34);
        let stop = Motors::default();
        assert_eq!(updates(&[Host(2)], &[Hid(5)], running), [(Host(2), stop), (Hid(5), running)]);
        assert_eq!(updates(&[Hid(5)], &[Host(2)], running), [(Hid(5), stop), (Host(2), running)]);
        assert_eq!(updates(&[Hid(5)], &[], running), [(Hid(5), stop)]);
        assert_eq!(updates(&[Hid(7)], &[Hid(7)], running), [(Hid(7), running)]);
    }

    #[test]
    fn idle_host_allows_hid_taps_and_axes() {
        let mut auto = Clocked::default();
        let idle = Some(pad(0));
        let moved = PadState { left_x: 0.8, ..pad(A) };
        let first = poll(&mut auto, idle, Some((1, moved))).unwrap();
        assert_eq!((first.left_x, first.buttons), (0.8, 0));
        assert_eq!(poll(&mut auto, idle, Some((1, pad(0)))), idle);
        assert_eq!(poll(&mut auto, idle, Some((1, pad(0)))), Some(pad(A)));
        assert_eq!(poll(&mut auto, idle, Some((1, pad(0)))), idle);
        let wheel = Some(PadState { left_trigger: 1.0, left_x: 0.4, ..pad(0) });
        let mut auto = Clocked::default();
        for _ in 0..2 {
            assert_eq!(poll(&mut auto, wheel, Some((1, pad(A)))), idle);
        }
        assert_eq!(poll(&mut auto, wheel, Some((1, pad(A)))), Some(pad(A)));
        assert_eq!(poll(&mut auto, wheel, Some((1, pad(0)))), idle);
        assert_eq!(auto.host, None); // A steady pedal cannot take rumble back.
    }

    #[test]
    fn two_quick_presses_stay_separate_beside_a_held_host_button() {
        let mut auto = Clocked::default();
        let host = Some(pad(B));
        for _ in 0..3 {
            poll(&mut auto, host, Some((1, pad(0))));
        }
        let seen = [A, 0, A, 0, 0, 0].map(|buttons| {
            poll(&mut auto, host, Some((1, pad(buttons)))).unwrap().buttons
        });
        assert_eq!(seen, [0, 0, A, 0, A, 0]);
    }

    #[test]
    fn remapped_press_wins_even_one_poll_apart_and_never_leaks_on_release() {
        for (host, hid) in [
            ([B, B, 0, 0, 0], [A, A, A, 0, 0]),
            ([0, B, B, 0, 0], [A, A, 0, 0, 0]),
            ([B, 0, 0, 0, 0], [0, A, 0, 0, 0]),
            ([0, B, 0, 0, 0], [A, 0, 0, 0, 0]),
        ] {
            let mut auto = Clocked::default();
            for (host, hid) in host.into_iter().zip(hid) {
                let routed = poll(&mut auto, Some(pad(host)), Some((1, pad(hid))));
                assert_eq!(routed.unwrap_or_default().buttons, 0);
                if host != 0 {
                    assert_eq!(auto.host, Some(PADS - 1));
                }
            }
        }
    }

    #[test]
    fn the_same_finger_counts_once_at_every_frame_rate() {
        let read = |auto: &mut AutoHid, now, host, hid| {
            let mut pads = [None; PADS];
            pads[0] = Some(pad(host));
            let mut reports = Vec::new();
            auto.sample(Mode::Auto, &pads, now, &mut reports, |out| out.push((1, pad(hid))));
            reports[0].1.buttons
        };
        for frame in [4_167, 6_944, 16_667, 33_333, 100_000] {
            // The remapping program's B is seen a frame later than the pad's A, a frame earlier, and with it.
            for (host, hid) in [([0, B, B, 0], [A, A, 0, 0]), ([B, B, 0, 0], [0, A, A, 0]), ([B, B, 0, 0], [A, A, 0, 0])] {
                let mut auto = AutoHid::default();
                for (i, (host, hid)) in (0..).zip(host.into_iter().zip(hid)) {
                    assert_eq!(read(&mut auto, i * frame, host, hid), 0, "{frame} us, {i}");
                }
            }
            // A press that is only the pad's comes with the first frame after the wait.
            let mut auto = AutoHid::default();
            assert_eq!((0..9).find(|&i| read(&mut auto, i * frame, 0, A) == A), Some(WAIT.div_ceil(frame)), "{frame} us");
        }
    }

    #[test]
    fn unrelated_overlap_rearms_without_disconnect_or_releasing_other_buttons() {
        let mut auto = Clocked::default();
        let idle = Some(pad(0));
        assert_eq!(poll(&mut auto, Some(pad(B)), Some((1, pad(A)))), idle);
        for _ in 0..2 {
            assert_eq!(poll(&mut auto, idle, Some((1, pad(A)))), idle);
        }
        for _ in 0..2 {
            assert_eq!(poll(&mut auto, idle, Some((1, pad(A | X)))), idle);
        }
        assert_eq!(poll(&mut auto, idle, Some((1, pad(A | X)))), Some(pad(X)));
        poll(&mut auto, idle, Some((1, pad(0))));
        for _ in 0..2 {
            assert_eq!(poll(&mut auto, idle, Some((1, pad(A)))), idle);
        }
        assert_eq!(poll(&mut auto, idle, Some((1, pad(A)))), Some(pad(A)));
    }

    #[test]
    fn a_later_host_press_does_not_interrupt_an_accepted_hold() {
        let mut auto = Clocked::default();
        for host in [0, 0, 0, B, B, 0] {
            let hid = poll(&mut auto, Some(pad(host)), Some((1, pad(A))));
            if host == B {
                assert_eq!(hid, Some(pad(A)));
            }
        }
        assert_eq!(poll(&mut auto, Some(pad(0)), Some((1, pad(0)))), Some(pad(0)));
    }

    #[test]
    fn reconnect_silence_and_slot_reuse_discard_stale_buttons() {
        let mut auto = Clocked::default();
        let idle = Some(pad(0));
        poll(&mut auto, idle, Some((1, pad(A))));
        for _ in 0..3 {
            assert_eq!(poll(&mut auto, idle, Some((2, pad(0)))), idle);
        }
        poll(&mut auto, idle, Some((2, pad(A))));
        assert_eq!(poll(&mut auto, idle, None), None);
        for _ in 0..3 {
            assert_eq!(poll(&mut auto, idle, Some((2, pad(0)))), idle);
        }
        assert_eq!(poll(&mut auto, Some(pad(B)), Some((2, pad(A)))), idle);
        assert_eq!(poll(&mut auto, None, Some((2, pad(A)))), Some(pad(A)));
        assert_eq!(poll(&mut auto, idle, Some((2, pad(A)))), Some(pad(A)));
        assert_eq!(poll(&mut auto, idle, Some((2, pad(A)))), Some(pad(A)));
    }

    #[test]
    fn host_keeps_rumble_at_rest_until_independent_hid_activity() {
        let mut auto = Clocked::default();
        let mut pads = [None; PADS];
        pads[0] = Some(pad(0));
        pads[2] = Some(pad(B));
        use MotorTarget::{Hid, Host};
        let mut sample = |pads: &[_; PADS], state| {
            let reports = auto.sample(Mode::Auto, pads, |out| out.extend([(1, state), (2, pad(0))]));
            let mut targets = Vec::new();
            auto.motor_targets(Mode::Auto, pads, &reports, &mut targets);
            targets
        };
        assert_eq!(sample(&pads, pad(A)), [Host(2)]);
        pads[2] = Some(pad(0));
        assert_eq!(sample(&pads, pad(0)), [Host(2)]);
        assert_eq!(sample(&pads, pad(0)), [Host(2)]);
        assert_eq!(sample(&pads, PadState { right_x: 0.8, ..pad(0) }), [Hid(1)]);
        assert_eq!(sample(&pads, pad(0)), [Hid(1)]);
        pads[2] = Some(pad(B));
        assert_eq!(sample(&pads, pad(A)), [Host(2)]);
        pads[2] = None; // A different idle slot remains.
        assert_eq!(sample(&pads, pad(0)), [Hid(1)]);
    }

    #[test]
    fn explicit_modes_do_not_replay_auto_buttons() {
        let mut auto = Clocked::default();
        let pads = [Some(pad(0)); PADS];
        for mode in [Mode::Native, Mode::Both, Mode::Off] {
            poll(&mut auto, Some(pad(0)), Some((1, pad(A))));
            let reports = auto.sample(mode, &pads, |out| {
                out.extend([(1, pad(X)), (2, pad(Y))]);
            });
            if matches!(mode, Mode::Native | Mode::Both) {
                assert_eq!(reports, [(1, pad(X)), (2, pad(Y))]);
            } else {
                assert!(reports.is_empty());
            }
            for _ in 0..3 {
                assert_eq!(poll(&mut auto, Some(pad(0)), Some((1, pad(0)))), Some(pad(0)));
            }
        }
    }

    #[test]
    fn native_takeover_stops_host_motors_once_and_respects_mute_on_fallback() {
        use MotorTarget::{Hid, Host};
        let auto = Clocked::default();
        let mut targets = Vec::new();
        let hosts = [Host(0), Host(1), Host(2), Host(3)];
        let pads = [Some(pad(0)); PADS];
        auto.motor_targets(Mode::Off, &pads, &[], &mut targets);
        assert_eq!(targets, hosts);
        auto.motor_targets(Mode::Native, &pads, &[(1, pad(0))], &mut targets);
        assert_eq!(targets, [Hid(1)]);
        let stop = Motors::default();
        assert_eq!(updates(&hosts, &targets, stop)[..4], hosts.map(|host| (host, stop)));
        auto.motor_targets(Mode::Native, &pads, &[], &mut targets);
        assert_eq!(targets, hosts);
        let mut expected = vec![(Hid(1), stop)];
        expected.extend(hosts.map(|host| (host, stop)));
        assert_eq!(updates(&[Hid(1)], &targets, stop), expected);
        auto.motor_targets(Mode::Both, &pads, &[(1, pad(0)), (2, pad(0))], &mut targets);
        assert_eq!(targets, [Host(0), Host(1), Host(2), Host(3), Hid(1), Hid(2)]);
    }

    #[test]
    fn native_preference_waits_for_reports_then_excludes_the_virtual_pad_even_at_rest() {
        let mut host = [None; PADS];
        host[2] = Some(PadState { buttons: B, ..Default::default() });
        let read = |mode, hid| {
            let mut pads = host;
            let active = any_pressed(&pads);
            let selected = select_host_pads(mode, &mut pads, active, hid, &[false; PADS]);
            let input = joined_input(mode, &pads, hid);
            (input.buttons, selected)
        };
        let idle = Some(PadState::default());
        let pressed = Some(PadState { buttons: A, ..Default::default() });
        assert_eq!(read(Mode::Native, None), (B, Some(LastInput::Pad)));
        assert_eq!(read(Mode::Native, pressed), (A, Some(LastInput::PlayStationPad)));
        assert_eq!(read(Mode::Native, idle), (0, None));
        assert_eq!(read(Mode::Native, None), (B, Some(LastInput::Pad)));
        assert_eq!(read(Mode::Native, pressed), (A, Some(LastInput::PlayStationPad)));
        assert_eq!(read(Mode::Both, idle), (B, Some(LastInput::Pad)));
        assert_eq!(read(Mode::Both, pressed), (A | B, Some(LastInput::PlayStationPad)));
    }

    #[test]
    fn a_real_xbox_pad_that_repeats_nothing_holds_no_press_back() {
        let presses = |own: bool, repeats: bool| {
            let mut auto = Clocked::default();
            auto.auto.own = [own; PADS];
            // Four presses of A, each for four readings, and then one of X: how many readings until it is there.
            for _ in 0..4 {
                for tick in 0..8 {
                    let held = if tick < 4 { A } else { 0 };
                    poll(&mut auto, Some(pad(if repeats { held } else { 0 })), Some((1, pad(held))));
                }
            }
            let host = Some(pad(if repeats { X } else { 0 }));
            (0..4).find(|_| poll(&mut auto, host, Some((1, pad(X)))).is_some_and(|hid| hid.buttons == X))
        };
        assert_eq!(presses(true, false), Some(0), "at once");
        assert_eq!(presses(false, false), Some(2), "it may be made of the PlayStation pad");
        assert_eq!(presses(true, true), None, "a program that says it is a real one");
    }

    #[test]
    fn two_players_presses_on_two_real_pads_all_count() {
        let mut auto = Clocked::default();
        auto.auto.own = [true; PADS];
        for tick in 0..24 {
            poll(&mut auto, Some(pad(0)), Some((1, pad(if tick % 8 < 4 { A } else { 0 }))));
        }
        for tick in 0..12 {
            let hid = pad(if tick % 2 == 0 { X } else { 0 });
            assert_eq!(poll(&mut auto, Some(pad(if tick % 3 == 0 { B } else { 0 })), Some((1, hid))), Some(hid), "{tick}");
        }
        // Another Windows pad may be a remapped one again.
        let mut pads = [Some(pad(0)); PADS];
        pads[0] = None;
        let reports = auto.sample(Mode::Auto, &pads, |out| out.push((1, pad(X))));
        assert_eq!(reports[0].1, pad(0));
    }

    #[test]
    fn a_second_playstation_pad_plays_and_only_the_one_played_with_shakes() {
        use MotorTarget::Hid;
        for mode in [Mode::Auto, Mode::Native] {
            let mut auto = Clocked::default();
            let mut step = |first, second| {
                let reports = auto.sample(mode, &[None; PADS], |out| out.extend([(1, pad(first)), (2, pad(second))]));
                let mut targets = Vec::new();
                auto.motor_targets(mode, &[None; PADS], &reports, &mut targets);
                (hids_input(&reports).unwrap().buttons, targets)
            };
            assert_eq!(step(0, 0).0, 0);
            assert_eq!(step(0, X), (X, vec![Hid(2)]), "{mode:?}");
            assert_eq!(step(0, 0), (0, vec![Hid(2)]));
            assert_eq!(step(A, X), (A | X, vec![Hid(2)]));
            assert_eq!(step(A, 0), (A, vec![Hid(1)]));
        }
        assert_eq!(hids_input(&[]), None);
    }

    #[test]
    fn a_worn_stick_is_no_hand() {
        let mut hands = Hands::default();
        let mut at = |left_x| hands.on(MotorTarget::Host(1), &PadState { left_x, ..pad(0) });
        for x in [0.35, 0.36, 0.34, 0.35] {
            assert_eq!(at(x), Hand::default());
        }
        assert_eq!(at(0.45), Hand { uses: true, holds: true });
        assert_eq!(at(0.45), Hand { uses: false, holds: true }, "held still");
        assert_eq!(at(0.9), Hand { uses: true, holds: true });
        hands.keep(|which| which != MotorTarget::Host(1));
        let mut at = |left_x| hands.on(MotorTarget::Host(1), &PadState { left_x, ..pad(0) });
        assert_eq!(at(0.45), Hand::default(), "a pad that came anew");
        assert!(hands.on(MotorTarget::Hid(1), &pad(A)).uses);
    }

    #[test]
    fn a_pad_a_program_makes_is_not_its_own() {
        assert!(is_its_own(0x045E, 0x0B13) && is_its_own(0x045E, 0x02FF) && is_its_own(0x0E6F, 0x0246));
        assert!(!is_its_own(0x045E, 0x028E) && !is_its_own(0x28DE, 0x11FF) && !is_its_own(0, 0));
    }

    #[test]
    fn a_pressed_nintendo_pad_is_selected_as_nintendo() {
        let mut pads = [None; PADS];
        pads[0] = Some(pad(A));
        pads[1] = Some(pad(0));
        let mut nintendo = [false; PADS];
        nintendo[0] = true;
        assert_eq!(select_host_pads(Mode::Auto, &mut pads, true, None, &nintendo), Some(LastInput::NintendoPad));
        // An idle Nintendo pad beside a pressed Xbox pad is not the one in use.
        pads[0] = Some(pad(0));
        pads[1] = Some(pad(A));
        assert_eq!(select_host_pads(Mode::Auto, &mut pads, true, None, &nintendo), Some(LastInput::Pad));
        // Unclassified pads stay plain pads.
        nintendo[0] = false;
        pads[0] = Some(pad(A));
        pads[1] = Some(pad(0));
        assert_eq!(select_host_pads(Mode::Auto, &mut pads, true, None, &nintendo), Some(LastInput::Pad));
        assert_eq!(select_host_pads(Mode::Auto, &mut pads, true, None, &[true; PADS]), Some(LastInput::NintendoPad));
    }
}
