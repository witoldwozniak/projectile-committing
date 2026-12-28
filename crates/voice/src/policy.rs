//! How long to wait and how sure to be, from `policy.json`. Times are in seconds.

use serde::Deserialize;
use voice_wire::{Measured, Patience};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// How sure the detector has to be that someone speaks, and below what it is silent.
    pub speech: f32,
    pub silence: f32,
    /// So much speech begins a turn. While the voice speaks it takes a little more, so that a cough doesn't stop it.
    pub begins_after: f32,
    pub interrupts_after: f32,
    /// So much from before that belongs to the turn too.
    pub lead: f32,
    /// After so much silence the model is asked whether the sentence is finished, and from this on it is.
    pub judged_after: f32,
    pub finished: f32,
    pub longest_turn: f32,
    pub patience: Pauses,
    pub between_sentences: f32,
    /// So many sentences are made before they are needed.
    pub ahead: usize,
    /// What the agent does is said after so long without a word.
    pub doing_after: f32,
    pub keeps_up: KeepsUp,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pauses {
    quick: Pause,
    normal: Pause,
    patient: Pause,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pause {
    /// A finished sentence ends the turn after this.
    pub pause: f32,
    /// Any silence does after this.
    pub longest: f32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeepsUp {
    begins: f32,
    speed: f32,
}

impl Policy {
    pub fn read() -> Policy {
        serde_json::from_str(include_str!("../policy.json")).expect("policy.json is part of the program and tested")
    }

    pub fn pause(&self, patience: Patience) -> Pause {
        match patience {
            Patience::Quick => self.patience.quick,
            Patience::Normal => self.patience.normal,
            Patience::Patient => self.patience.patient,
        }
    }
}

impl KeepsUp {
    pub fn is_met(&self, measured: Measured) -> bool {
        measured.begins <= self.begins && measured.speed >= self.speed
    }
}
