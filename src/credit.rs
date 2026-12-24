//! The credit MET's licences ask for. Show it wherever a forecast is shown, and say what was
//! changed, such as that the hours are summed up into days.

/// The words to show.
pub const TEXT: &str = "Data from MET Norway";

/// Where the words link to: MET Norway.
pub const URL: &str = "https://www.met.no/en";

/// The licences the data is free to use under, either one, as name and address.
pub const LICENCES: [(&str, &str); 2] = [
    ("CC BY 4.0", "https://creativecommons.org/licenses/by/4.0/"),
    ("NLOD 2.0", "https://data.norge.no/nlod/en/2.0"),
];
