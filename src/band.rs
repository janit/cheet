pub const TONE_SPACING_HZ: f64 = 46.875;
pub const BASS_SPACING_HZ: f64 = TONE_SPACING_HZ / 4.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandPlan {
    pub low_hz: f64,
    pub high_hz: f64,
    pub tones_per_slot: usize,
    pub guard_bins: usize,
    pub spacing_hz: f64,
}

impl BandPlan {
    pub fn new(
        low_hz: f64,
        high_hz: f64,
        tones_per_slot: usize,
        guard_bins: usize,
    ) -> Result<Self, String> {
        if !(200.0..=20000.0).contains(&low_hz) {
            return Err("the band must be between 200 and 20000 Hz, low below high".into());
        }
        Self::with_spacing(low_hz, high_hz, tones_per_slot, guard_bins, TONE_SPACING_HZ)
    }

    pub fn bass(
        low_hz: f64,
        high_hz: f64,
        tones_per_slot: usize,
        guard_bins: usize,
    ) -> Result<Self, String> {
        if !(40.0..=1000.0).contains(&low_hz) || high_hz > 1000.0 {
            return Err("the bass band must be between 40 and 1000 Hz, low below high".into());
        }
        Self::with_spacing(low_hz, high_hz, tones_per_slot, guard_bins, BASS_SPACING_HZ)
    }

    fn with_spacing(
        low_hz: f64,
        high_hz: f64,
        tones_per_slot: usize,
        guard_bins: usize,
        spacing_hz: f64,
    ) -> Result<Self, String> {
        if !(2..=16).contains(&tones_per_slot) || !tones_per_slot.is_power_of_two() {
            return Err("tones per slot must be 2, 4, 8 or 16".into());
        }
        if high_hz <= low_hz || high_hz > 20000.0 {
            return Err("the band must end above where it starts and below 20000 Hz".into());
        }
        let plan = Self {
            low_hz,
            high_hz,
            tones_per_slot,
            guard_bins,
            spacing_hz,
        };
        if plan.slots() == 0 {
            return Err("the band is too narrow for even one slot".into());
        }
        Ok(plan)
    }

    pub fn channel(number: usize) -> Self {
        let low = 1000.0 * number as f64;
        Self::new(low, low + 1000.0, 4, 2).expect("channels 1 to 6 are valid")
    }

    pub fn bits_per_symbol(&self) -> usize {
        self.tones_per_slot.trailing_zeros() as usize
    }

    fn first_bin(&self) -> usize {
        (self.low_hz / self.spacing_hz).ceil() as usize
    }

    fn slot_bins(&self) -> usize {
        self.tones_per_slot + self.guard_bins
    }

    pub fn slots(&self) -> usize {
        let last = (self.high_hz / self.spacing_hz).floor() as usize;
        let usable = (last + 1).saturating_sub(self.first_bin()) + self.guard_bins;
        usable / self.slot_bins()
    }

    pub fn tone_bin(&self, slot: usize, tone: usize) -> usize {
        assert!(
            slot < self.slots() && tone < self.tones_per_slot,
            "slot {slot} tone {tone} is outside the plan"
        );
        self.first_bin() + slot * self.slot_bins() + tone
    }

    pub fn tone_hz(&self, slot: usize, tone: usize) -> f64 {
        self.tone_bin(slot, tone) as f64 * self.spacing_hz
    }

    pub fn preferred_slot(&self, id: &[u8]) -> usize {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for &b in id {
            hash = (hash ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
        (hash % self.slots() as u64) as usize
    }

    pub fn free_slot(&self, id: &[u8], busy: &[bool]) -> Option<usize> {
        let start = self.preferred_slot(id);
        (0..self.slots())
            .map(|n| (start + n) % self.slots())
            .find(|&slot| !busy.get(slot).copied().unwrap_or(false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_1000_hz_channel_holds_four_clients_of_four_tones() {
        let plan = BandPlan::channel(2);
        assert_eq!(plan.slots(), 4);
        for slot in 0..4 {
            for tone in 0..4 {
                let hz = plan.tone_hz(slot, tone);
                assert!((2000.0..=3000.0).contains(&hz), "{hz}");
            }
        }
    }

    #[test]
    fn a_wider_band_holds_more_clients() {
        assert_eq!(BandPlan::new(1000.0, 5000.0, 4, 1).unwrap().slots(), 17);
        assert_eq!(BandPlan::new(2000.0, 3000.0, 2, 1).unwrap().slots(), 7);
    }

    #[test]
    fn a_busy_preferred_slot_moves_to_the_next_free_one() {
        let plan = BandPlan::channel(2);
        let id = [9u8; 8];
        let preferred = plan.preferred_slot(&id);
        let mut busy = vec![false; plan.slots()];
        busy[preferred] = true;
        assert_eq!(
            plan.free_slot(&id, &busy),
            Some((preferred + 1) % plan.slots())
        );
        assert_eq!(plan.free_slot(&id, &[true; 4]), None);
    }
}
