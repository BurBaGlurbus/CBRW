//! Bustling Buttons (`GameModeButtons`): one after the other presses one of five buttons,
//! and one of them is deadly.

use super::super::super::facts::{BUTTONS, ButtonState, TURN_SECONDS, share};
use super::super::super::packet::{HostPacket, ModeState, PlayerId};
use super::super::Host;
use super::Rules;
use bevy::math::Vec3;
use std::collections::BTreeSet;

/// Seconds for everybody together.
const LIMIT: f64 = 150.0;
/// Seconds until everybody sees what a button does, and until the next player's turn.
const REVEAL: f64 = 3.0;
const PAUSE: f64 = 2.0;
/// The buttons come up again when fewer than this are left.
const FEWEST_BUTTONS: usize = 2;

/// What comes next.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    NextTurn,
    /// Nobody has pressed anything.
    TooSlow,
    Reveal(i32),
}

#[derive(Default)]
pub(in super::super) struct Buttons {
    order: Vec<PlayerId>,
    /// Place of the current player in the order.
    turn: Option<usize>,
    /// The round goes on while more than this many live.
    survivors: usize,
    ends_at: f64,
    deadly: i32,
    down: BTreeSet<i32>,
    step: Option<(f64, Step)>,
}

impl Buttons {
    fn player(&self) -> Option<PlayerId> {
        self.order.get(self.turn?).copied()
    }

    /// The next living player in the order.
    fn after(&self, place: Option<usize>, living: &[PlayerId]) -> Option<usize> {
        let first = place.map_or(0, |place| place + 1);
        (first..first + self.order.len())
            .map(|place| place % self.order.len())
            .find(|&place| living.contains(&self.order[place]))
    }
}

impl Host {
    /// `0x11C7AB0`.
    pub(super) fn open_buttons(&mut self) {
        let order = self.living();
        self.rules = Rules::Buttons(Buttons {
            survivors: match order.len() {
                0..5 => 1,
                players => share(players, 0.65),
            },
            order,
            ends_at: self.now + LIMIT,
            deadly: self.random.i32(0..BUTTONS),
            step: Some((self.now + PAUSE, Step::NextTurn)),
            ..Buttons::default()
        });
    }

    pub(super) fn run_buttons(&mut self) {
        let now = self.now;
        if self.phase() != ModeState::Playing {
            return;
        }
        let Rules::Buttons(buttons) = &mut self.rules else {
            return;
        };
        let Some((_, step)) = buttons.step.filter(|(due, _)| now >= *due) else {
            return;
        };
        let player = buttons.player();
        buttons.step = Some((now + PAUSE, Step::NextTurn));
        match step {
            Step::NextTurn => self.next_button_turn(),
            Step::TooSlow => self.eliminate(player.unwrap_or(0), Vec3::ZERO),
            Step::Reveal(button) if button == buttons.deadly => {
                self.tell_button_state(ButtonState::Deadly);
                self.eliminate(player.unwrap_or(0), Vec3::ZERO);
                self.reset_buttons();
            }
            Step::Reveal(_) => self.tell_button_state(ButtonState::Harmless),
        }
    }

    /// `0x11C8E10`.
    fn next_button_turn(&mut self) {
        let now = self.now;
        let living = self.living();
        let Rules::Buttons(buttons) = &mut self.rules else {
            return;
        };
        let turn = buttons.after(buttons.turn, &living);
        let over = living.len() <= buttons.survivors.max(1) || now >= buttons.ends_at;
        let Some(turn) = turn.filter(|_| !over) else {
            buttons.step = None;
            return self.finish_round();
        };
        let next = buttons.after(Some(turn), &living).unwrap_or(turn);
        let packet = HostPacket::ButtonNextPlayer {
            player: buttons.order[turn],
            next: buttons.order[next],
        };
        buttons.turn = Some(turn);
        buttons.step = Some((now + f64::from(TURN_SECONDS), Step::TooSlow));
        let few = BUTTONS as usize - buttons.down.len() < FEWEST_BUTTONS;
        self.tell_all(&packet);
        if few {
            self.reset_buttons();
        }
        self.tell_button_state(ButtonState::Choose);
    }

    fn reset_buttons(&mut self) {
        let deadly = self.random.i32(0..BUTTONS);
        if let Rules::Buttons(buttons) = &mut self.rules {
            buttons.down.clear();
            buttons.deadly = deadly;
        }
        self.tell_button_state(ButtonState::Reset);
    }

    fn tell_button_state(&mut self, state: ButtonState) {
        let state = state.into();
        self.tell_all(&HostPacket::ButtonState { state });
    }

    /// `ServerHandle.ButtonPressed` `0xBEA210`.
    pub(in super::super) fn press_button(&mut self, player: PlayerId, button: i32) {
        const NAME: &str = "PressButton";
        let now = self.now;
        let Rules::Buttons(buttons) = &mut self.rules else {
            return self.complain(player, NAME, "is for another mode");
        };
        if !(0..BUTTONS).contains(&button) {
            return self.complain(player, NAME, "names an unknown button");
        }
        let waiting = matches!(buttons.step, Some((_, Step::TooSlow)));
        if !waiting || buttons.player() != Some(player) || !buttons.down.insert(button) {
            return;
        }
        buttons.step = Some((now + REVEAL, Step::Reveal(button)));
        self.tell_all(&HostPacket::ButtonPressed { player, button });
    }
}
