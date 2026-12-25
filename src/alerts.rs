//! MET's weather warnings (MetAlerts) as this package keeps and hands out: every warning MET has out
//! now, at sea as on land, each with its shape and its texts in one language.
//!
//! The only code that reads the format of MET's MetAlerts (the GeoJSON one, which MET calls beta) is
//! here. It never drops a warning it cannot read in full: what it does not understand is kept as
//! `Unknown` or left `None`, and an answer it cannot take in whole is an error, so that neither can
//! be read as "no warnings".

use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::Error;
use crate::forecast::YEARS;

/// Far above the warnings MET has out at once, which are some tens (all of a month are some
/// hundreds). More is broken or forged.
const MOST_ALERTS: usize = 2000;

/// The language of the texts. Everything else in the answer is the same in both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    /// Bokmål.
    Norwegian,
    /// English.
    English,
}

impl Language {
    /// MET's code: `no` or `en`.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Norwegian => "no",
            Self::English => "en",
        }
    }
}

/// The warnings MET has out now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alerts {
    /// When MET last changed the list (`lastChange`), which is not when it was fetched.
    pub updated_at: Option<Timestamp>,
    /// The warnings, in MET's order. Empty when MET has none out, and only then.
    ///
    /// Each answer is the whole list: MET leaves out a warning that a newer one has replaced, so put
    /// this list in the place of the last one and do not merge them.
    pub list: Vec<Alert>,
}

impl Alerts {
    /// The warnings [in force](Alert::is_in_force) at `now`, at sea and on land.
    pub fn in_force(&self, now: Timestamp) -> impl Iterator<Item = &Alert> {
        self.list.iter().filter(move |alert| alert.is_in_force(now))
    }
}

/// One warning, for one area.
///
/// A text MET left out or left empty is `None`, as is a time or a number that cannot be read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alert {
    /// MET's CAP identifier, the same in both languages. It names a message, not a danger: an
    /// update has one of its own, so do not rely on it to drop duplicates.
    pub id: String,
    /// Whether it is new, replaces an earlier one, or calls one off.
    pub message: MessageType,
    /// Real, or a test.
    pub status: Status,
    /// What it warns of.
    pub event: Event,
    /// Its colour.
    pub level: Level,
    /// How severe the weather is expected to be.
    pub severity: Severity,
    /// How sure MET is.
    pub certainty: Certainty,
    /// Over land or at sea.
    pub domain: Domain,
    /// When what is warned of is expected to begin.
    pub onset: Option<Timestamp>,
    /// Until when the warning holds, unless replaced or called off before. It does not say when the
    /// weather gets better: that is [`ending`](Self::ending).
    pub expires: Option<Timestamp>,
    /// When the weather is expected to be over. Often absent, as for forest fire.
    pub ending: Option<Timestamp>,
    /// The area in words. It is written in the language asked for.
    pub area: Option<String>,
    /// The counties it touches, as their numbers. None at sea, as a rule. The list may be empty
    /// or incomplete: never rule a warning out because a county is not in it.
    pub counties: Vec<String>,
    /// The municipalities it touches, as their numbers. MET often leaves them out, so this too may
    /// be empty or incomplete and must not be used to rule a warning out.
    pub municipalities: Vec<String>,
    /// The area's shape. `None` when MET gave none that can be read in full: the warning then holds
    /// somewhere, and a map should not take it to hold nowhere.
    pub shape: Option<Vec<Polygon>>,
    /// The lowest height the warning is about, in metres above sea level.
    pub altitude: Option<f64>,
    /// The highest height it is about, in metres above sea level.
    pub ceiling: Option<f64>,
    /// MET's one-line summary: event, level, area and times.
    pub title: Option<String>,
    /// What the warning is called, such as "High forest fire danger".
    pub name: Option<String>,
    /// What is expected.
    pub description: Option<String>,
    /// What to do.
    pub instruction: Option<String>,
    /// What may happen.
    pub consequences: Option<String>,
    /// How to be on guard, such as "Be prepared".
    pub response: Option<String>,
    /// How serious it is, such as "Severe situation".
    pub seriousness: Option<String>,
    /// What the weather is expected to exceed, such as `20.8 m/s`, as MET writes it.
    pub trigger_level: Option<String>,
    /// The name of an extreme weather, given to red warnings.
    pub incident: Option<String>,
    /// MET's page about this kind of warning, an `http` or `https` address.
    pub web: Option<String>,
    /// Where MET is reached, an `http` or `https` address.
    pub contact: Option<String>,
    /// A picture of the area, an `http` or `https` address, when MET names one.
    pub map: Option<String>,
}

impl Alert {
    /// Whether this message takes a warning away: MET calls off one sent by mistake
    /// ([`MessageType::Cancel`]), and tells that the danger is over with an update at
    /// [`Level::Green`]. It stays in the list for about an hour, to be told and not to be drawn.
    #[must_use]
    pub fn is_lifted(&self) -> bool {
        self.message == MessageType::Cancel || self.level == Level::Green
    }

    /// Whether to warn of it at `now`: it is not [lifted](Self::is_lifted), not a test, and has not
    /// run out. It may be yet to [begin](Self::onset).
    #[must_use]
    pub fn is_in_force(&self, now: Timestamp) -> bool {
        !self.is_lifted() && self.status != Status::Test && self.expires.is_none_or(|expires| now < expires)
    }
}

/// An outer ring and the holes in it, each a closed ring of `[longitude, latitude]` in degrees.
pub type Polygon = Vec<Vec<[f64; 2]>>;

/// Declares an enum of MET's codes, which keeps one it does not know and is serialised as the code.
macro_rules! codes {
    (
        $(#[$doc:meta])*
        $name:ident {
            $($(#[$variant_doc:meta])* $variant:ident = $code:literal,)*
        }
    ) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(from = "String", into = "String")]
        #[non_exhaustive]
        pub enum $name {
            $($(#[$variant_doc])* $variant,)*
            /// What MET sent that this package does not know, or an empty string when it sent nothing.
            Unknown(String),
        }

        impl $name {
            /// MET's code.
            #[must_use]
            pub fn code(&self) -> &str {
                match self {
                    $(Self::$variant => $code,)*
                    Self::Unknown(code) => code,
                }
            }
        }

        impl From<String> for $name {
            fn from(code: String) -> Self {
                match code.as_str() {
                    $($code => Self::$variant,)*
                    _ => Self::Unknown(code),
                }
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.code().to_owned()
            }
        }
    };
}

codes! {
    /// What is warned of (MET's `event`).
    Event {
        /// Strong wind or gusts over land.
        Wind = "wind",
        /// Gale at sea and along the coast.
        Gale = "gale",
        /// Much rain.
        Rain = "rain",
        /// Much snow.
        Snow = "snow",
        /// Ice: slippery roads and ground.
        Ice = "ice",
        /// Very heavy showers, which may flood.
        RainFlood = "rainFlood",
        /// Blowing and drifting snow.
        BlowingSnow = "blowingSnow",
        /// High water along the coast and in the fjords.
        StormSurge = "stormSurge",
        /// A polar low.
        PolarLow = "polarLow",
        /// Forest fire danger.
        ForestFire = "forestFire",
        /// Icing on ships.
        Icing = "icing",
        /// Much lightning.
        Lightning = "lightning",
    }
}

codes! {
    /// The colour of a warning (MET's `awareness_level`). A level that is not known is not no
    /// level: show such a warning.
    Level {
        /// The danger is over, or the warning was a mistake. See [`Alert::is_lifted`]. Only when
        /// MET says green wherever it gives a colour, and no other level's number beside it.
        Green = "green",
        /// Be aware.
        Yellow = "yellow",
        /// Be prepared.
        Orange = "orange",
        /// Take action: extreme weather.
        Red = "red",
    }
}

impl Level {
    /// The level as a number, 1 for green to 4 for red, as Meteoalarm counts.
    #[must_use]
    pub fn number(&self) -> Option<u8> {
        match self {
            Self::Green => Some(1),
            Self::Yellow => Some(2),
            Self::Orange => Some(3),
            Self::Red => Some(4),
            Self::Unknown(_) => None,
        }
    }
}

codes! {
    /// How severe (MET's `severity`, as CAP has it).
    Severity {
        /// Only on a warning that is lifted.
        Minor = "Minor",
        /// Moderate.
        Moderate = "Moderate",
        /// Severe.
        Severe = "Severe",
        /// Extreme.
        Extreme = "Extreme",
    }
}

codes! {
    /// How sure (MET's `certainty`).
    Certainty {
        /// It is happening.
        Observed = "Observed",
        /// More likely than not.
        Likely = "Likely",
        /// It may happen.
        Possible = "Possible",
    }
}

codes! {
    /// Where (MET's `geographicDomain`). Only [`Marine`](Self::Marine) is for boats: one that is not
    /// known may be about land.
    Domain {
        /// Over land.
        Land = "land",
        /// Coastal waters and sea areas.
        Marine = "marine",
    }
}

codes! {
    /// What the message is (MET's `type`, CAP's `msgType`).
    MessageType {
        /// A new warning.
        Alert = "Alert",
        /// It replaces an earlier one, which MET no longer lists.
        Update = "Update",
        /// It calls off one that was sent by mistake.
        Cancel = "Cancel",
    }
}

codes! {
    /// Real or not (MET's `status`).
    Status {
        /// A real warning.
        Actual = "Actual",
        /// A test.
        Test = "Test",
    }
}

impl Alerts {
    /// Read the body of a `current.json` answer.
    pub(crate) fn read(body: &[u8]) -> Result<Self, Error> {
        let document: Document = serde_json::from_slice(body).map_err(|error| Error::Unreadable(error.to_string()))?;
        if document.kind != "FeatureCollection" {
            return Err(Error::Unreadable(format!("it is a {:?}", document.kind)));
        }
        if document.features.len() > MOST_ALERTS {
            return Err(Error::Unreadable(format!(
                "it has {} warnings",
                document.features.len()
            )));
        }

        Ok(Self {
            updated_at: document.last_change.as_ref().and_then(time),
            list: document
                .features
                .into_iter()
                .map(Feature::alert)
                .collect::<Result<_, _>>()?,
        })
    }
}

// MET's format, as far as it is read. A list of warnings, each with properties and an identifier, is
// required: without those the format has changed. Anything else that is missing or of another kind
// than expected costs that one value and no warning.

#[derive(Deserialize)]
struct Document {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "lastChange")]
    last_change: Option<Value>,
    features: Vec<Feature>,
}

#[derive(Deserialize)]
struct Feature {
    properties: Properties,
    #[serde(default)]
    geometry: Value,
    #[serde(default)]
    when: Value,
}

#[derive(Deserialize)]
#[serde(transparent)]
struct Properties(Map<String, Value>);

impl Feature {
    fn alert(self) -> Result<Alert, Error> {
        let Self {
            properties,
            geometry,
            when,
        } = self;
        let interval = |end: usize| when.get("interval").and_then(|ends| ends.get(end)).and_then(time);
        let id = properties
            .text("id")
            .ok_or_else(|| Error::Unreadable("a warning has no id".to_owned()))?;

        Ok(Alert {
            id,
            message: properties.code("type"),
            status: properties.code("status"),
            event: properties.code("event"),
            level: properties.level(),
            severity: properties.code("severity"),
            certainty: properties.code("certainty"),
            domain: properties.code("geographicDomain"),
            onset: interval(0),
            expires: interval(1),
            ending: properties.0.get("eventEndingTime").and_then(time),
            area: properties.text("area"),
            counties: properties.numbers_of("county"),
            municipalities: properties.numbers_of("municipality"),
            shape: shape(&geometry),
            altitude: properties.metres("altitude_above_sea_level"),
            ceiling: properties.metres("ceiling_above_sea_level"),
            title: properties.text("title"),
            name: properties.text("eventAwarenessName"),
            description: properties.text("description"),
            instruction: properties.text("instruction"),
            consequences: properties.text("consequences"),
            response: properties.text("awarenessResponse"),
            seriousness: properties.text("awarenessSeriousness"),
            trigger_level: properties.text("triggerLevel"),
            incident: properties.text("incidentName"),
            web: properties.0.get("web").and_then(address),
            contact: properties.0.get("contact").and_then(address),
            map: properties.picture(),
        })
    }
}

impl Properties {
    fn text(&self, name: &str) -> Option<String> {
        self.0.get(name).and_then(string).map(str::to_owned)
    }

    fn code<C: From<String>>(&self, name: &str) -> C {
        C::from(self.text(name).unwrap_or_default())
    }

    /// The colour, from `awareness_level` (`"2; yellow; Moderate"`) and `riskMatrixColor`
    /// (`"Yellow"`). MET says they agree; should they not, the more serious warning colour holds.
    /// Green takes a warning out of force, so it is the answer only when every field given says it.
    fn level(&self) -> Level {
        let given: Vec<Level> = ["awareness_level", "riskMatrixColor"]
            .into_iter()
            .filter_map(|name| self.colour(name))
            .collect();
        let warns = given
            .iter()
            .filter(|level| level.number() > Level::Green.number())
            .max_by_key(|level| level.number());
        let unknown = given.iter().find(|level| level.number().is_none());

        warns
            .or(unknown)
            .or(given.first())
            .cloned()
            .unwrap_or_else(|| Level::Unknown(String::new()))
    }

    /// The colour one field names, or what it holds instead. `None` for a field that is not given:
    /// absent, `null` or empty.
    fn colour(&self, name: &str) -> Option<Level> {
        let text = match self.0.get(name)? {
            Value::Null => return None,
            value @ Value::String(_) => string(value)?.to_owned(),
            other => other.to_string(),
        };
        // `awareness_level` is number, colour and severity; `riskMatrixColor` is the colour alone.
        let mut parts = text.split(';').map(str::trim);
        let (number, colour) = match (parts.next(), parts.next()) {
            (Some(number), Some(colour)) => (number, colour),
            (colour, _) => ("", colour.unwrap_or_default()),
        };
        let level = Level::from(colour.to_ascii_lowercase());
        // Green with another level's number is at odds with itself, and takes nothing down.
        if level == Level::Green && !matches!(number, "" | "1") {
            return Some(Level::Unknown(text));
        }

        Some(level)
    }

    /// A height, which MET has sent both as a number and as text.
    fn metres(&self, name: &str) -> Option<f64> {
        let value = self.0.get(name)?;

        value
            .as_f64()
            .or_else(|| string(value)?.parse().ok())
            .filter(|metres| metres.is_finite())
    }

    fn numbers_of(&self, name: &str) -> Vec<String> {
        let values = self.0.get(name).and_then(Value::as_array);

        values
            .into_iter()
            .flatten()
            .filter_map(|value| match value {
                Value::Number(number) => Some(number.to_string()),
                value => string(value).map(str::to_owned),
            })
            .collect()
    }

    /// The first picture among the `resources`.
    fn picture(&self) -> Option<String> {
        self.0
            .get("resources")?
            .as_array()?
            .iter()
            .filter(|resource| {
                resource
                    .get("mimeType")
                    .and_then(string)
                    .is_some_and(|kind| kind.starts_with("image/"))
            })
            .find_map(|resource| resource.get("uri").and_then(address))
    }
}

/// Text without the space around it, which MET leaves on some; `None` when nothing is left.
fn string(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|text| !text.is_empty())
}

/// An address fit to link to.
fn address(value: &Value) -> Option<String> {
    string(value)
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
        .map(str::to_owned)
}

fn time(value: &Value) -> Option<Timestamp> {
    string(value)?.parse().ok().filter(|time| YEARS.contains(time))
}

/// A GeoJSON `Polygon` or `MultiPolygon`. One ring that cannot be read gives no shape at all: a
/// part of an area would say that the warning does not hold in the rest.
fn shape(geometry: &Value) -> Option<Vec<Polygon>> {
    let coordinates = geometry.get("coordinates")?;

    match geometry.get("type")?.as_str()? {
        "Polygon" => Some(vec![polygon(coordinates)?]),
        "MultiPolygon" => each(coordinates, polygon),
        _ => None,
    }
}

fn polygon(rings: &Value) -> Option<Polygon> {
    each(rings, ring)
}

/// A closed ring around an area: its points are not all on one line.
fn ring(points: &Value) -> Option<Vec<[f64; 2]>> {
    let points = each(points, position)?;
    let first = points.first()?;
    // From the first point, in whole ten-millionths of a degree (about a centimetre), so that
    // being on a line is exact.
    let mut offsets = points
        .iter()
        .map(|point| [0, 1].map(|axis| ((point[axis] - first[axis]) * 1e7).round() as i128));
    let along = offsets.find(|offset| *offset != [0, 0])?;
    let an_area = points.last() == Some(first) && offsets.any(|[x, y]| along[0] * y != along[1] * x);

    an_area.then_some(points)
}

/// Every item of an array that has some, read by `read`, or nothing.
fn each<T>(values: &Value, read: impl Fn(&Value) -> Option<T>) -> Option<Vec<T>> {
    let values = values.as_array().filter(|values| !values.is_empty())?;

    values.iter().map(read).collect()
}

/// `[longitude, latitude]`, and whatever height may follow them.
fn position(value: &Value) -> Option<[f64; 2]> {
    let longitude = value.get(0)?.as_f64()?;
    let latitude = value.get(1)?.as_f64()?;
    let on_earth = (-180.0..=180.0).contains(&longitude) && (-90.0..=90.0).contains(&latitude);

    on_earth.then_some([longitude, latitude])
}
