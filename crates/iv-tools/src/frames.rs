//! Which frame of an animation is shown. The time is passed in.
use std::num::NonZeroU32;

/// Stands in for a delay of zero.
const SHORTEST_MS: u32 = 10;

#[derive(Debug, Clone)]
pub struct Player {
    delays: Vec<u32>,
    plays: Option<NonZeroU32>,
    frame: usize,
    /// Time the current frame has been shown.
    elapsed: u64,
    /// Plays completed before the current one.
    done: u32,
    playing: bool,
    /// The last play ran out: playing again starts over.
    finished: bool,
}

impl Player {
    /// Starts playing at the first frame. `plays` is how often it runs, `None` for ever.
    pub fn new(delays_ms: impl IntoIterator<Item = u32>, plays: Option<NonZeroU32>) -> Self {
        let delays: Vec<u32> = delays_ms.into_iter().map(|d| if d == 0 { SHORTEST_MS } else { d }).collect();
        let playing = delays.len() > 1;
        Self { delays, plays, frame: 0, elapsed: 0, done: 0, playing, finished: false }
    }

    pub fn frame(&self) -> usize {
        self.frame
    }

    pub fn frame_count(&self) -> usize {
        self.delays.len()
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Milliseconds until the next frame is due; `None` while nothing is going to change.
    pub fn time_to_next(&self) -> Option<u64> {
        self.playing.then(|| u64::from(self.delays[self.frame]).saturating_sub(self.elapsed).max(1))
    }

    /// Lets `ms` pass. Returns whether another frame is shown now.
    pub fn advance(&mut self, ms: u64) -> bool {
        if !self.playing {
            return false;
        }
        let before = self.frame;
        self.elapsed = self.elapsed.saturating_add(ms);
        // whole rounds lead back to the same frame: count them instead of walking them
        let round: u64 = self.delays.iter().map(|&d| u64::from(d)).sum();
        let mut rounds = self.elapsed / round;
        if let Some(plays) = self.plays {
            rounds = rounds.min(u64::from(plays.get() - 1 - self.done));
            self.done += rounds as u32;
        }
        self.elapsed -= rounds * round;
        while self.elapsed >= u64::from(self.delays[self.frame]) {
            let delay = u64::from(self.delays[self.frame]);
            if self.frame + 1 < self.delays.len() {
                self.frame += 1;
            } else if self.plays.is_none_or(|p| self.done + 1 < p.get()) {
                self.done = self.done.saturating_add(1);
                self.frame = 0;
            } else {
                self.playing = false;
                self.finished = true;
                self.elapsed = 0;
                break;
            }
            self.elapsed -= delay;
        }
        self.frame != before
    }

    /// Goes `by` frames forward or back, wrapping around, and pauses. The plays count anew.
    pub fn step(&mut self, by: isize) {
        let count = self.delays.len() as isize;
        if count < 2 {
            return;
        }
        self.frame = (self.frame as isize + by % count).rem_euclid(count) as usize;
        self.playing = false;
        self.finished = false;
        self.elapsed = 0;
        self.done = 0;
    }

    /// Pauses or plays.
    pub fn toggle(&mut self) {
        if self.delays.len() < 2 {
            return;
        }
        if self.finished {
            self.frame = 0;
            self.done = 0;
            self.finished = false;
        }
        self.playing = !self.playing;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(plays: u32) -> Player {
        Player::new([100, 200, 300], NonZeroU32::new(plays))
    }

    #[test]
    fn starts_playing_and_each_frame_keeps_its_own_delay() {
        let mut p = player(0);
        assert!(p.is_playing());
        assert_eq!((p.frame(), p.frame_count(), p.time_to_next()), (0, 3, Some(100)));
        assert!(!p.advance(99));
        assert_eq!(p.time_to_next(), Some(1));
        assert!(p.advance(1));
        assert_eq!((p.frame(), p.time_to_next()), (1, Some(200)));
    }

    #[test]
    fn a_late_call_skips_frames_without_losing_time() {
        let mut p = player(0);
        assert!(p.advance(350));
        assert_eq!((p.frame(), p.time_to_next()), (2, Some(250)));
        // many hours later, on a round number of rounds
        assert!(!p.advance(600 * 1_000_000));
        assert_eq!((p.frame(), p.time_to_next()), (2, Some(250)));
    }

    #[test]
    fn stops_on_the_last_frame_after_the_last_play_and_starts_over() {
        let mut p = player(2);
        p.advance(600);
        assert!(p.is_playing() && p.frame() == 0);
        assert!(p.advance(u64::MAX));
        assert_eq!((p.frame(), p.is_playing(), p.time_to_next()), (2, false, None));
        assert!(!p.advance(1000));
        p.toggle();
        assert_eq!((p.frame(), p.is_playing()), (0, true));
        p.advance(600);
        assert!(p.is_playing(), "both plays are there again");
    }

    #[test]
    fn a_step_wraps_pauses_and_counts_the_plays_anew() {
        let mut p = player(1);
        p.step(-1);
        assert_eq!((p.frame(), p.is_playing(), p.time_to_next()), (2, false, None));
        p.step(1);
        assert_eq!(p.frame(), 0);
        p.step(2);
        p.toggle();
        assert_eq!(p.frame(), 2, "plays on from where the step left it");
        p.advance(300);
        assert!(!p.is_playing());
        p.step(-2);
        p.toggle();
        assert_eq!(p.frame(), 0);
        assert!(p.advance(100) && p.is_playing());
    }

    #[test]
    fn pausing_keeps_the_place() {
        let mut p = player(0);
        p.advance(150);
        p.toggle();
        assert!(!p.advance(10_000));
        p.toggle();
        assert_eq!((p.frame(), p.time_to_next()), (1, Some(150)));
    }

    #[test]
    fn a_single_frame_never_plays_and_zero_delays_are_waited_for() {
        for mut p in [Player::new([50], None), Player::new([], None)] {
            p.toggle();
            p.step(1);
            assert!(!p.is_playing() && !p.advance(1000) && p.frame() == 0);
        }
        let p = Player::new([0, 0], None);
        assert!(p.time_to_next().is_some_and(|t| t >= 1));
    }
}
