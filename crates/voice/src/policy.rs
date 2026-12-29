//! How long to wait and how sure to be, from `policy.json`. Times are in seconds.

use serde::Deserialize;
use voice_wire::{Measured, Patience};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// How sure the detector has to be that someone speaks. While the app's voice speaks less is enough, because the
    /// echo canceller muffles whoever talks over it, and leaves next to nothing of the voice itself.
    pub sure: Sure,
    pub sure_over_voice: Sure,
    /// So much speech begins a turn, and stops the voice. If it was only a cough, the voice goes on after a moment.
    pub begins_after: f32,
    /// So much of its own voice the echo canceller has to hear until it knows the room. Before that nobody can interrupt by
    /// talking, because the voice would interrupt itself: in 9 of 72 first sentences, and in none after this.
    pub learns_echo: f32,
    /// So long it takes at most until somebody who talks is noticed. So who is noticed sooner after that began before it.
    /// Who is noticed later may have done so too, because the canceller takes whole words away while it learns. Then the
    /// recording, cleaned once more, has to show that nobody talked earlier.
    pub doubts: f32,
    /// So much from before that belongs to the turn too.
    pub lead: f32,
    /// After so much silence the model is asked whether the sentence is finished, and from this on it is.
    pub judged_after: f32,
    pub finished: f32,
    /// Between this and that the model doesn't know.
    pub unsure: f32,
    /// Who has talked no longer than this may have given an answer from `finished.json`, which is looked up early.
    pub short_answer: f32,
    /// Who begins again so soon after their turn goes on with what they said.
    pub goes_on: f32,
    pub longest_turn: f32,
    pub patience: Pauses,
    pub between_sentences: f32,
    /// So many sentences are made before they are needed.
    pub ahead: usize,
    /// What the agent does is said after so long without a word.
    pub doing_after: f32,
    /// Words with more letters than this aren't read back. That takes 20 seconds, and nobody remembers more.
    pub longest_read_back: usize,
    /// So long a "yes" answers the question whether to send something. After that it is a message like any other.
    pub question_waits: f32,
    /// Voices stay loaded for so long after the last conversation.
    pub unloaded_after: f32,
    pub keeps_up: KeepsUp,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sure {
    pub speech: f32,
    /// Below this they have stopped.
    pub silence: f32,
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
    /// One that may be finished does after this.
    pub unsure: f32,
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
