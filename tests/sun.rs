//! Sunrise and sunset against published times.
//!
//! The times are the U.S. Naval Observatory's, in UTC, from its Astronomical Applications
//! "Complete Sun and Moon Data for One Day" service, <https://aa.usno.navy.mil/data/RS_OneDay>,
//! read on 2026-12-24.

use laravel::time::civil::{Date, date};
use laravel::time::tz::TimeZone;
use laravel::time::{SignedDuration, Timestamp};
use laravel_yr::{Place, Sun};

const OSLO: (f64, f64) = (59.9139, 10.7522);
const TROMSO: (f64, f64) = (69.6496, 18.956);

fn sun(at: (f64, f64), date: Date, zone: &str) -> Sun {
    let place = Place::new(at.0, at.1, None).expect("a place");

    Sun::on(place, date, &TimeZone::get(zone).expect("a time zone"))
}

fn utc(date: Date, hour: i8, minute: i8) -> Timestamp {
    date.at(hour, minute, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)
        .expect("a time")
        .timestamp()
}

#[test]
fn sunrise_and_sunset_are_within_two_minutes_of_the_published_times() {
    let cases = [
        (OSLO, date(2026, 3, 20), (5, 19), (17, 31)),
        (OSLO, date(2026, 6, 21), (1, 54), (20, 44)),
        (OSLO, date(2026, 9, 23), (5, 3), (17, 14)),
        (OSLO, date(2026, 12, 21), (8, 18), (14, 12)),
        (TROMSO, date(2026, 2, 1), (8, 24), (13, 33)),
        (TROMSO, date(2026, 3, 20), (4, 44), (17, 2)),
        (TROMSO, date(2026, 5, 10), (0, 25), (21, 2)),
        (TROMSO, date(2026, 9, 23), (4, 28), (16, 43)),
        (TROMSO, date(2026, 11, 10), (7, 57), (12, 58)),
        // The last sunrise before the polar night: the sun is up for twenty minutes.
        (TROMSO, date(2026, 11, 27), (10, 20), (10, 42)),
    ];

    for (place, day, rise, set) in cases {
        let Sun::RisesAndSets { sunrise, sunset } = sun(place, day, "Europe/Oslo") else {
            panic!("the sun rises and sets at {place:?} on {day}");
        };

        for (what, got, published) in [
            ("sunrise", sunrise, utc(day, rise.0, rise.1)),
            ("sunset", sunset, utc(day, set.0, set.1)),
        ] {
            let off = got.duration_since(published).abs();
            assert!(
                off <= SignedDuration::from_mins(2),
                "{what} at {place:?} on {day}: {got}, published {published}",
            );
            assert_eq!(got.as_second() % 60, 0, "a whole minute");
        }
    }
}

#[test]
fn before_the_midnight_sun_it_sets_after_midnight() {
    // USNO for 17 May: the sun rises at 23:18 UTC the day before and sets at 22:28 UTC, which in
    // Tromsø is 01:18 on the 17th and 00:28 on the 18th.
    let Sun::RisesAndSets { sunrise, sunset } = sun(TROMSO, date(2026, 5, 17), "Europe/Oslo") else {
        panic!("it still rises and sets");
    };

    assert!(sunrise.duration_since(utc(date(2026, 5, 16), 23, 18)).abs() <= SignedDuration::from_mins(2));
    assert!(sunset.duration_since(utc(date(2026, 5, 17), 22, 28)).abs() <= SignedDuration::from_mins(2));
    let zone = TimeZone::get("Europe/Oslo").expect("a time zone");
    assert_eq!(sunset.to_zoned_datetime(zone).date(), date(2026, 5, 18));
}

#[test]
fn far_north_there_is_midnight_sun_and_polar_night() {
    for day in [date(2026, 5, 19), date(2026, 6, 21)] {
        assert_eq!(sun(TROMSO, day, "Europe/Oslo"), Sun::MidnightSun, "{day}");
    }
    for day in [date(2026, 11, 28), date(2026, 12, 21)] {
        assert_eq!(sun(TROMSO, day, "Europe/Oslo"), Sun::PolarNight, "{day}");
    }
    // South of the equator it is the other way round.
    assert_eq!(sun((-77.85, 166.67), date(2026, 12, 21), "UTC"), Sun::MidnightSun);
    assert_eq!(sun((-77.85, 166.67), date(2026, 6, 21), "UTC"), Sun::PolarNight);
    // The pole itself is a place too.
    assert_eq!(sun((90.0, 0.0), date(2026, 6, 21), "UTC"), Sun::MidnightSun);
}

#[test]
fn sunrise_is_on_the_date_asked_for_also_far_from_utc() {
    let places = [
        ((1.87, -157.4), "Pacific/Kiritimati"),
        ((-14.28, -170.7), "Pacific/Pago_Pago"),
        ((-36.85, 174.76), "Pacific/Auckland"),
        ((21.3, -157.86), "Pacific/Honolulu"),
    ];
    let day = date(2026, 3, 10);

    for (place, zone) in places {
        let Sun::RisesAndSets { sunrise, sunset } = sun(place, day, zone) else {
            panic!("the sun rises and sets in {zone}");
        };
        let zone = TimeZone::get(zone).expect("a time zone");

        assert_eq!(sunrise.to_zoned_datetime(zone.clone()).date(), day, "{zone:?}");
        assert_eq!(sunset.to_zoned_datetime(zone.clone()).date(), day, "{zone:?}");
        assert!(sunrise < sunset);
    }
}
