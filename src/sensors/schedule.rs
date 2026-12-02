//! When the PMS5003 runs, settles, counts and rests.
//!
//! The fan and laser wear out with run time, so the sensor sleeps between
//! short bursts. Every cycle wakes the sensor, waits for the fan to settle,
//! averages every frame for a short window, then sleeps until the next cycle.
//! The why, with sources, is on the docs site's particle sensor page.
//!
//! Every sampling and upload interval lives in the block below.
//! docs.air-iq.net reads this block from each shipped release, so keep each
//! entry as a `///` doc followed by `pub const NAME: u64 = <value>;`.

/// How often the SHT30 is read and the screen and BLE live view get a fresh
/// sample. The SHT30 is also read once right after boot.
pub const CLIMATE_INTERVAL_MS: u64 = 20_000;

/// How often the averaged reading is uploaded.
pub const UPLOAD_INTERVAL_MS: u64 = 10 * 60_000;

/// One wake, warm-up, sample and sleep cycle: two per 10-minute upload.
pub const PMS_CYCLE_MS: u64 = 5 * 60_000;

/// Time after waking before frames count. The datasheet asks for at least
/// 30 s for the fan to settle (`docs/datasheets/`, page 10).
pub const PMS_WARM_UP_MS: u64 = 30_000;

/// How long frames are averaged once settled: about 13 frames at the
/// sensor's steady 2.3 s output rate, more when the air changes fast.
pub const PMS_SAMPLE_MS: u64 = 30_000;

/// How long to wait for the first frame after a wake before sending the wake
/// again. Awake, the sensor sends a frame at least every 2.3 s.
pub const PMS_REWAKE_AFTER_MS: u64 = 5_000;

/// How many times one burst re-sends the wake before giving up until the next.
pub const PMS_REWAKES: u32 = 3;

/// Failed reads in a row that count as a fault, even mid-burst.
pub const PMS_ERRORS_FOR_FAULT: u32 = 5;

// Checked at compile time, so a future edit can't quietly break them.
const _: () = assert!(PMS_WARM_UP_MS >= 30_000, "datasheet minimum warm-up");
const _: () = assert!(
    PMS_WARM_UP_MS + PMS_SAMPLE_MS < PMS_CYCLE_MS,
    "the sensor must get some rest every cycle"
);
const _: () = assert!(
    UPLOAD_INTERVAL_MS % PMS_CYCLE_MS == 0,
    "every upload should average the same number of bursts"
);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PmsPhase {
    /// Fan and laser on; frames are ignored while the fan settles.
    WarmingUp,
    /// Fan and laser on; every frame is averaged.
    Sampling,
    /// Fan and laser off.
    Asleep,
}

/// Where the sensor should be at `ms_since_boot`. Cycles start at boot, so
/// the first reading after power-on also waits out the warm-up.
pub fn pms_phase(ms_since_boot: u64) -> PmsPhase {
    let into_cycle = ms_since_boot % PMS_CYCLE_MS;
    if into_cycle < PMS_WARM_UP_MS {
        PmsPhase::WarmingUp
    } else if into_cycle < PMS_WARM_UP_MS + PMS_SAMPLE_MS {
        PmsPhase::Sampling
    } else {
        PmsPhase::Asleep
    }
}

/// What the main loop should do with the sensor on this tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PmsAction {
    Wake,
    /// The sensor stayed silent after a wake; send the wake again.
    Rewake,
    Sleep,
    Nothing,
}

/// Decides when to wake and sleep the PMS5003 and which frames count.
///
/// It follows the sensor's real state, not phase changes, so a long blocking
/// task (an upload, an OTA download) can't skip a wake or shorten the warm-up.
#[derive(Debug)]
pub struct PmsDutyCycle {
    /// When the sensor was last woken, or `None` while it sleeps.
    awake_since_ms: Option<u64>,
    /// Whether the sensor has sent anything since it was last woken.
    heard: bool,
    /// Wakes re-sent in this burst.
    rewakes: u32,
}

impl PmsDutyCycle {
    /// For a sensor that is running as of `now_ms`, as it is after power-on.
    pub fn new_awake(now_ms: u64) -> Self {
        Self {
            awake_since_ms: Some(now_ms),
            heard: false,
            rewakes: 0,
        }
    }

    /// Call whenever the sensor sends something, even a frame that doesn't count.
    pub fn heard(&mut self) {
        self.heard = true;
    }

    /// Call on every loop tick and carry out the returned action.
    pub fn tick(&mut self, now_ms: u64) -> PmsAction {
        match (pms_phase(now_ms), self.awake_since_ms) {
            (PmsPhase::Asleep, Some(_)) => {
                self.awake_since_ms = None;
                PmsAction::Sleep
            }
            (PmsPhase::WarmingUp | PmsPhase::Sampling, None) => {
                self.awake_since_ms = Some(now_ms);
                self.heard = false;
                self.rewakes = 0;
                PmsAction::Wake
            }
            // A wake can get lost (see `Pms5003Command::Wake`). Re-sending it
            // restarts the warm-up, so a late start never shortens it.
            (_, Some(since))
                if !self.heard
                    && self.rewakes < PMS_REWAKES
                    && now_ms.saturating_sub(since) >= PMS_REWAKE_AFTER_MS =>
            {
                self.awake_since_ms = Some(now_ms);
                self.rewakes += 1;
                PmsAction::Rewake
            }
            _ => PmsAction::Nothing,
        }
    }

    pub fn is_awake(&self) -> bool {
        self.awake_since_ms.is_some()
    }

    /// Whether a frame arriving at `now_ms` belongs in the average: the cycle
    /// is in its sampling window and the sensor has been awake for the whole
    /// warm-up.
    pub fn counts_frames(&self, now_ms: u64) -> bool {
        pms_phase(now_ms) == PmsPhase::Sampling
            && self
                .awake_since_ms
                .is_some_and(|since| now_ms.saturating_sub(since) >= PMS_WARM_UP_MS)
    }
}

/// Whether the PMS5003 is delivering. A burst with no frames, or reads
/// failing in a row, is a fault: LED code 1 and `no PM reading` on screen.
#[derive(Debug, Default)]
pub struct PmsHealth {
    burst_frames: u32,
    /// Frames in the sampling window that counted nothing (see
    /// `PmReading::measured_nothing`), left out of the average.
    empty_frames: u32,
    silent: bool,
    errors: u32,
}

impl PmsHealth {
    /// `woke` is whether the boot-time wake reached the sensor; if not, it
    /// counts as silent until a frame arrives.
    pub fn new(woke: bool) -> Self {
        Self {
            silent: !woke,
            ..Self::default()
        }
    }

    /// A frame that went into the average.
    pub fn counted_frame(&mut self) {
        self.burst_frames += 1;
        self.silent = false;
        self.errors = 0;
    }

    /// A frame in the sampling window that counted nothing. It's left out
    /// of the average; a burst of only these is as silent as no frames.
    pub fn empty_frame(&mut self) {
        self.empty_frames = self.empty_frames.saturating_add(1);
    }

    /// Empty frames so far in this burst.
    pub fn empty_frames(&self) -> u32 {
        self.empty_frames
    }

    /// A good frame during the warm-up, which doesn't count yet.
    pub fn settling_frame(&mut self) {
        self.errors = 0;
    }

    pub fn read_failed(&mut self) {
        self.errors = self.errors.saturating_add(1);
    }

    /// The burst is over: returns how many frames it counted. A burst with
    /// none marks the sensor silent.
    pub fn burst_ended(&mut self) -> u32 {
        let frames = core::mem::take(&mut self.burst_frames);
        self.empty_frames = 0;
        if frames == 0 {
            self.silent = true;
        }
        frames
    }

    pub fn faulted(&self) -> bool {
        self.silent || self.errors >= PMS_ERRORS_FOR_FAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The timings the docs and the app describe (readings every 20 s,
    /// uploads every 10 min, a burst every 5 min). If this fails, update
    /// them too.
    #[test]
    fn intervals_are_unchanged() {
        assert_eq!(CLIMATE_INTERVAL_MS, 20_000);
        assert_eq!(UPLOAD_INTERVAL_MS, 600_000);
        assert_eq!(PMS_CYCLE_MS, 300_000);
        assert_eq!(PMS_WARM_UP_MS, 30_000);
        assert_eq!(PMS_SAMPLE_MS, 30_000);
        assert_eq!(PMS_REWAKE_AFTER_MS, 5_000);
        assert_eq!(PMS_REWAKES, 3);
        assert_eq!(PMS_ERRORS_FOR_FAULT, 5);
    }

    #[test]
    fn health_faults_on_an_empty_burst_until_a_frame_counts() {
        let mut health = PmsHealth::new(true);
        assert!(!health.faulted());
        health.settling_frame();
        assert_eq!(health.burst_ended(), 0);
        assert!(health.faulted(), "frames during the warm-up don't count");
        health.counted_frame();
        assert!(!health.faulted());
        health.counted_frame();
        assert_eq!(health.burst_ended(), 2);
        assert!(!health.faulted());
    }

    #[test]
    fn a_burst_of_only_empty_frames_is_silent() {
        let mut health = PmsHealth::new(true);
        health.empty_frame();
        health.empty_frame();
        assert_eq!(health.empty_frames(), 2);
        assert_eq!(health.burst_ended(), 0);
        assert!(health.faulted());
        assert_eq!(health.empty_frames(), 0, "each burst starts afresh");
    }

    #[test]
    fn health_faults_on_errors_in_a_row() {
        let mut health = PmsHealth::new(true);
        for _ in 1..PMS_ERRORS_FOR_FAULT {
            health.read_failed();
        }
        assert!(!health.faulted());
        health.settling_frame();
        for _ in 0..PMS_ERRORS_FOR_FAULT {
            health.read_failed();
        }
        assert!(health.faulted());
        health.counted_frame();
        assert!(!health.faulted());
    }

    #[test]
    fn a_failed_boot_wake_is_a_fault_until_a_frame_counts() {
        let mut health = PmsHealth::new(false);
        assert!(health.faulted());
        health.counted_frame();
        assert!(!health.faulted());
    }

    /// Runs the duty cycle from boot in 50 ms loop ticks and records each
    /// wake or sleep with its time.
    fn actions_until(end_ms: u64) -> Vec<(u64, PmsAction)> {
        let mut duty = PmsDutyCycle::new_awake(0);
        (0..end_ms)
            .step_by(50)
            .map(|ms| {
                // A healthy sensor, which always answers.
                duty.heard();
                (ms, duty.tick(ms))
            })
            .filter(|(_, action)| *action != PmsAction::Nothing)
            .collect()
    }

    #[test]
    fn wakes_and_sleeps_once_per_cycle() {
        assert_eq!(
            actions_until(2 * PMS_CYCLE_MS),
            vec![
                (60_000, PmsAction::Sleep),
                (PMS_CYCLE_MS, PmsAction::Wake),
                (PMS_CYCLE_MS + 60_000, PmsAction::Sleep),
            ]
        );
    }

    #[test]
    fn rewakes_a_silent_sensor_and_restarts_the_warm_up() {
        let mut duty = PmsDutyCycle::new_awake(0);
        assert_eq!(duty.tick(PMS_REWAKE_AFTER_MS - 1), PmsAction::Nothing);
        assert_eq!(duty.tick(PMS_REWAKE_AFTER_MS), PmsAction::Rewake);
        assert!(!duty.counts_frames(PMS_WARM_UP_MS));
        assert!(duty.counts_frames(PMS_REWAKE_AFTER_MS + PMS_WARM_UP_MS));
        duty.heard();
        assert_eq!(duty.tick(2 * PMS_REWAKE_AFTER_MS), PmsAction::Nothing);
    }

    #[test]
    fn rewakes_a_few_times_per_burst_only() {
        let mut duty = PmsDutyCycle::new_awake(0);
        let rewakes = (0..60_000)
            .step_by(50)
            .filter(|&ms| duty.tick(ms) == PmsAction::Rewake)
            .count();
        assert_eq!(rewakes, PMS_REWAKES as usize);
        assert_eq!(duty.tick(60_000), PmsAction::Sleep);
        // The next burst gets its own tries.
        assert_eq!(duty.tick(PMS_CYCLE_MS), PmsAction::Wake);
        assert_eq!(
            duty.tick(PMS_CYCLE_MS + PMS_REWAKE_AFTER_MS),
            PmsAction::Rewake
        );
    }

    #[test]
    fn a_sensor_that_answers_is_left_alone() {
        let mut duty = PmsDutyCycle::new_awake(0);
        duty.heard();
        let rewakes = (0..60_000)
            .step_by(50)
            .filter(|&ms| duty.tick(ms) == PmsAction::Rewake)
            .count();
        assert_eq!(rewakes, 0);
    }

    #[test]
    fn counts_frames_only_after_the_warm_up() {
        let mut duty = PmsDutyCycle::new_awake(0);
        assert!(!duty.counts_frames(0));
        assert!(!duty.counts_frames(29_999));
        assert!(duty.counts_frames(30_000));
        assert!(duty.counts_frames(59_999));
        assert_eq!(duty.tick(60_000), PmsAction::Sleep);
        assert!(!duty.counts_frames(60_000));
        assert!(!duty.is_awake());
    }

    #[test]
    fn a_late_wake_still_gets_the_full_warm_up() {
        let mut duty = PmsDutyCycle::new_awake(0);
        assert_eq!(duty.tick(60_000), PmsAction::Sleep);
        // The loop was blocked through the next wake-up time and comes back
        // in the middle of the sampling window.
        let late = PMS_CYCLE_MS + 40_000;
        assert_eq!(duty.tick(late), PmsAction::Wake);
        assert!(!duty.counts_frames(late));
        assert!(!duty.counts_frames(PMS_CYCLE_MS + 59_999));
        // That burst is skipped rather than shortened; the next one is normal.
        assert_eq!(duty.tick(PMS_CYCLE_MS + 60_000), PmsAction::Sleep);
        assert_eq!(duty.tick(2 * PMS_CYCLE_MS), PmsAction::Wake);
        assert!(duty.counts_frames(2 * PMS_CYCLE_MS + PMS_WARM_UP_MS));
    }

    #[test]
    fn first_cycle_warms_up_samples_then_sleeps() {
        assert_eq!(pms_phase(0), PmsPhase::WarmingUp);
        assert_eq!(pms_phase(29_999), PmsPhase::WarmingUp);
        assert_eq!(pms_phase(30_000), PmsPhase::Sampling);
        assert_eq!(pms_phase(59_999), PmsPhase::Sampling);
        assert_eq!(pms_phase(60_000), PmsPhase::Asleep);
        assert_eq!(pms_phase(PMS_CYCLE_MS - 1), PmsPhase::Asleep);
    }

    #[test]
    fn cycles_repeat() {
        for cycle in 1..5 {
            let start = cycle * PMS_CYCLE_MS;
            assert_eq!(pms_phase(start), PmsPhase::WarmingUp);
            assert_eq!(pms_phase(start + PMS_WARM_UP_MS), PmsPhase::Sampling);
            assert_eq!(
                pms_phase(start + PMS_WARM_UP_MS + PMS_SAMPLE_MS),
                PmsPhase::Asleep
            );
        }
    }

    #[test]
    fn runs_a_fifth_of_the_time() {
        let awake = (0..PMS_CYCLE_MS)
            .step_by(1_000)
            .filter(|&ms| pms_phase(ms) != PmsPhase::Asleep)
            .count();
        assert_eq!(awake, 60, "60 s awake in every 300 s cycle");
    }
}
