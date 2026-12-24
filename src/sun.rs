//! Sunrise and sunset, worked out here with no request.
//!
//! The sums are those of NOAA's solar calculator, after Meeus' *Astronomical Algorithms*:
//! <https://gml.noaa.gov/grad/solcalc/calcdetails.html>. Sunrise and sunset are when the top of
//! the sun is at the horizon of a place at sea level, with the usual allowance for the air bending
//! the light. Hills and the height of the place are not taken into account.
//!
//! The times are within about two minutes of the U.S. Naval Observatory's. In the days around the
//! start and end of midnight sun and polar night, where the sun only grazes the horizon, a small
//! difference in the sums moves them more, and the answers can disagree about which day is the
//! first without a sunrise or a sunset.

use laravel::time::civil::Date;
use laravel::time::tz::TimeZone;
use laravel::time::{SignedDuration, Timestamp};
use serde::Serialize;

use crate::met::Place;

const SECONDS_PER_DAY: f64 = 86_400.0;
/// The earth turns a degree in four minutes.
const SECONDS_PER_DEGREE: f64 = 240.0;
/// How far the sun's centre is from straight up when it rises and sets, in degrees: 90, plus its
/// radius, plus the bending of the light.
const HORIZON: f64 = 90.833;

/// What the sun does on one date at one place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sun {
    /// It rises and sets, to the nearest minute.
    RisesAndSets {
        /// Sunrise.
        sunrise: Timestamp,
        /// Sunset. Far north in the days before midnight sun it can be after midnight, on the next
        /// date, and the sunrise before midnight, on the one before.
        sunset: Timestamp,
    },
    /// It does not set.
    MidnightSun,
    /// It does not rise.
    PolarNight,
}

impl Sun {
    /// The sunrise and sunset around the middle of `date`, a date in `zone`.
    ///
    /// # Panics
    ///
    /// Panics for dates at the very ends of the calendar, in the years -9999 and 9999.
    #[must_use]
    pub fn on(place: Place, date: Date, zone: &TimeZone) -> Self {
        let midday = date
            .at(12, 0, 0, 0)
            .to_zoned_datetime(zone.clone())
            .expect("the middle of a date is a time")
            .timestamp()
            .as_second() as f64;
        let longitude = place.longitude();
        let noon = solar_noon(midday, longitude, Solar::at(midday).equation_of_time);

        // -1 is before noon, 1 after. The sun moves during the hours between, so each pass takes
        // its position at the time the last one found.
        let horizon = |side: f64| -> Result<Timestamp, Self> {
            let mut time = noon;
            for _ in 0..3 {
                let solar = Solar::at(time);
                let angle = solar.hour_angle(place.latitude())?;
                time = solar_noon(noon, longitude, solar.equation_of_time) + side * angle * SECONDS_PER_DEGREE;
            }

            Ok(to_the_minute(time))
        };

        match (horizon(-1.0), horizon(1.0)) {
            (Ok(sunrise), Ok(sunset)) => Self::RisesAndSets { sunrise, sunset },
            (Err(polar), _) | (_, Err(polar)) => polar,
        }
    }
}

/// When the sun is highest, nearest to `near`. Times are seconds since 1970.
fn solar_noon(near: f64, longitude: f64, equation_of_time: f64) -> f64 {
    // Seconds after midnight UTC.
    let of_day = SECONDS_PER_DAY / 2.0 - longitude * SECONDS_PER_DEGREE - equation_of_time;
    let half = SECONDS_PER_DAY / 2.0;

    near + (of_day - near.rem_euclid(SECONDS_PER_DAY) + half).rem_euclid(SECONDS_PER_DAY) - half
}

fn to_the_minute(seconds: f64) -> Timestamp {
    let whole = (seconds / 60.0).round() as i64 * 60;

    Timestamp::UNIX_EPOCH + SignedDuration::from_secs(whole)
}

/// Where the sun stands at one moment.
struct Solar {
    /// Degrees north of the equator.
    declination: f64,
    /// How far a sundial is ahead of a clock, in seconds.
    equation_of_time: f64,
}

impl Solar {
    fn at(seconds: f64) -> Self {
        // Julian centuries since noon on 1 January 2000.
        let century = (seconds / SECONDS_PER_DAY + 2_440_587.5 - 2_451_545.0) / 36_525.0;
        let mean_longitude = (280.466_46 + century * (36_000.769_83 + century * 0.000_303_2)).to_radians();
        let anomaly = (357.529_11 + century * (35_999.050_29 - 0.000_153_7 * century)).to_radians();
        let eccentricity = 0.016_708_634 - century * (0.000_042_037 + 0.000_000_126_7 * century);
        let centre = anomaly.sin() * (1.914_602 - century * (0.004_817 + 0.000_014 * century))
            + (2.0 * anomaly).sin() * (0.019_993 - 0.000_101 * century)
            + (3.0 * anomaly).sin() * 0.000_289;
        let node = (125.04 - 1_934.136 * century).to_radians();
        let longitude = (mean_longitude.to_degrees() + centre - 0.005_69 - 0.004_78 * node.sin()).to_radians();
        let arc_seconds = 21.448 - century * (46.815 + century * (0.000_59 - century * 0.001_813));
        let obliquity = (23.0 + (26.0 + arc_seconds / 60.0) / 60.0 + 0.002_56 * node.cos()).to_radians();

        let y = (obliquity / 2.0).tan().powi(2);
        let equation = y * (2.0 * mean_longitude).sin() - 2.0 * eccentricity * anomaly.sin()
            + 4.0 * eccentricity * y * anomaly.sin() * (2.0 * mean_longitude).cos()
            - 0.5 * y * y * (4.0 * mean_longitude).sin()
            - 1.25 * eccentricity * eccentricity * (2.0 * anomaly).sin();

        Self {
            declination: (obliquity.sin() * longitude.sin()).asin().to_degrees(),
            equation_of_time: equation.to_degrees() * SECONDS_PER_DEGREE,
        }
    }

    /// How many degrees of the earth's turn lie between noon and the sun at the horizon, or why it
    /// does not get there.
    fn hour_angle(&self, latitude: f64) -> Result<f64, Sun> {
        let latitude = latitude.to_radians();
        let declination = self.declination.to_radians();
        let cosine =
            HORIZON.to_radians().cos() / (latitude.cos() * declination.cos()) - latitude.tan() * declination.tan();

        if cosine > 1.0 {
            Err(Sun::PolarNight)
        } else if cosine < -1.0 {
            Err(Sun::MidnightSun)
        } else {
            Ok(cosine.acos().to_degrees())
        }
    }
}
