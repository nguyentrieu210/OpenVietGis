//! Signed elevation-change volumes on a regular grid: after - before, positive is fill.
//! A change within the deadband counts as unchanged area, not as a partial volume.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    pub total_cells: u64,
    pub valid_cells: u64,
    pub missing_cells: u64,
    pub valid_area_m2: f64,
    pub missing_area_m2: f64,
    pub mean_delta_m: f64,
    pub min_delta_m: f64,
    pub max_delta_m: f64,
    pub cut_m3: f64,
    pub fill_m3: f64,
    pub net_m3: f64,
    pub unchanged_area_m2: f64,
}
/// Kahan-compensated sum.
#[derive(Default)]
struct Sum {
    sum: f64,
    c: f64,
}
impl Sum {
    fn add(&mut self, v: f64) {
        let y = v - self.c;
        let t = self.sum + y;
        self.c = (t - self.sum) - y;
        self.sum = t;
    }
}
pub struct Volume {
    area: f64,
    deadband: f64,
    valid: u64,
    unchanged: u64,
    cut: Sum,
    fill: Sum,
    delta: Sum,
    min: f64,
    max: f64,
}
impl Volume {
    pub fn new(cell_area_m2: f64, deadband_m: f64) -> Self {
        Self {
            area: cell_area_m2,
            deadband: deadband_m,
            valid: 0,
            unchanged: 0,
            cut: Sum::default(),
            fill: Sum::default(),
            delta: Sum::default(),
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
        }
    }
    /// Adds the finite signed change `d` (metres) of one cell.
    pub fn add(&mut self, d: f64) {
        self.valid += 1;
        self.delta.add(d);
        self.min = self.min.min(d);
        self.max = self.max.max(d);
        if d.abs() <= self.deadband {
            self.unchanged += 1;
        } else if d > 0. {
            self.fill.add(d * self.area);
        } else {
            self.cut.add(-d * self.area);
        }
    }
    pub fn valid(&self) -> u64 {
        self.valid
    }
    /// Totals over `total` cells; cells never added are missing. None without any added cell.
    pub fn stats(&self, total: u64) -> Option<Stats> {
        (self.valid > 0 && self.valid <= total).then(|| Stats {
            total_cells: total,
            valid_cells: self.valid,
            missing_cells: total - self.valid,
            valid_area_m2: self.valid as f64 * self.area,
            missing_area_m2: (total - self.valid) as f64 * self.area,
            mean_delta_m: self.delta.sum / self.valid as f64,
            min_delta_m: self.min,
            max_delta_m: self.max,
            cut_m3: self.cut.sum,
            fill_m3: self.fill.sum,
            net_m3: self.fill.sum - self.cut.sum,
            unchanged_area_m2: self.unchanged as f64 * self.area,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signs_deadband_and_missing_cells() {
        let mut v = Volume::new(4., 0.1);
        for d in [2., -1., 0.05] {
            v.add(d);
        }
        let s = v.stats(4).unwrap();
        assert_eq!((s.cut_m3, s.fill_m3, s.net_m3), (4., 8., 4.));
        assert_eq!((s.valid_cells, s.missing_cells), (3, 1));
        assert_eq!((s.unchanged_area_m2, s.missing_area_m2), (4., 4.));
        assert_eq!((s.min_delta_m, s.max_delta_m), (-1., 2.));
        assert!((s.mean_delta_m - 1.05 / 3.).abs() < 1e-12);
        assert!(Volume::new(1., 0.).stats(1).is_none());
        assert!(v.stats(2).is_none());
    }
}
