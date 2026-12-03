//! Design climate data for one location. No UI code in here.
//!
//! SketchLoads ships no copied climate tables. The default location holds placeholder values
//! marked [CHECK]; the engineer enters or imports the project's design data (Design data window).

use serde::{Deserialize, Serialize};

pub const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MonthDesign {
    /// design (daily maximum) dry-bulb, °C
    pub db: f64,
    /// coincident wet-bulb, °C
    pub wb: f64,
    /// daily range of dry-bulb, K
    pub range: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Location {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    /// standard time zone, hours ahead of UTC
    pub tz_hours: f64,
    /// where the numbers came from, and when
    pub source: String,
    /// winter design dry-bulb, °C
    pub winter_db: f64,
    pub months: Vec<MonthDesign>,
}

impl Default for Location {
    /// [CHECK] Placeholder: Brisbane's position with the same summer design point in every month.
    fn default() -> Self {
        Location {
            name: "Brisbane".into(),
            latitude: -27.47,
            longitude: 153.03,
            tz_hours: 10.0,
            source: "[CHECK] placeholder values, not from a climate source. Enter the project's design data.".into(),
            winter_db: 5.0,
            months: vec![MonthDesign { db: 32.0, wb: 25.0, range: 8.0 }; 12],
        }
    }
}

impl Location {
    pub fn month(&self, m: usize) -> MonthDesign {
        self.months.get(m).copied().unwrap_or(MonthDesign { db: 32.0, wb: 25.0, range: 8.0 })
    }
    /// The month with the highest design dry-bulb (first one on a tie).
    pub fn hottest_month(&self) -> usize {
        let mut best = 0;
        for m in 1..12 {
            if self.month(m).db > self.month(best).db {
                best = m;
            }
        }
        best
    }
}

/// Outdoor dry-bulb at a clock hour of the design day: a sine through the daily maximum at 15:00
/// and the minimum (maximum − range) at 03:00. [CHECK] against a measured daily profile.
pub fn hourly_temp(db_max: f64, range: f64, hour: f64) -> f64 {
    db_max - range / 2.0 * (1.0 - (2.0 * std::f64::consts::PI * (hour - 15.0) / 24.0).cos())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn daily_profile() {
        // max 32, range 8: 32 at 15:00, 24 at 03:00, 28 at 09:00 and 21:00
        assert!((hourly_temp(32.0, 8.0, 15.0) - 32.0).abs() < 1e-9);
        assert!((hourly_temp(32.0, 8.0, 3.0) - 24.0).abs() < 1e-9);
        assert!((hourly_temp(32.0, 8.0, 9.0) - 28.0).abs() < 1e-9);
        assert!((hourly_temp(32.0, 8.0, 21.0) - 28.0).abs() < 1e-9);
    }
    #[test]
    fn location_round_trip_and_defaults() {
        let l: Location = serde_json::from_str(r#"{"name":"Site","latitude":-33.9}"#).unwrap();
        assert_eq!(l.name, "Site");
        assert_eq!(l.months.len(), 12);
        let mut l = Location::default();
        l.months[1].db = 35.0;
        assert_eq!(l.hottest_month(), 1);
        let back: Location = serde_json::from_str(&serde_json::to_string(&l).unwrap()).unwrap();
        assert_eq!(back, l);
    }
}
