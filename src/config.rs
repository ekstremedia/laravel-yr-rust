//! The package's settings, read from the environment.

use laravel::config::Section;

/// How the package is set up. An application can change the defaults in `with_config`:
///
/// ```no_run
/// use laravel::Application;
/// use laravel_yr::YrConfig;
///
/// Application::configure().with_config(|config, env| {
///     // Off until `YR_ENABLED` says otherwise.
///     config.section_mut::<YrConfig>().enabled = env.get("YR_ENABLED").unwrap_or(false);
/// });
/// ```
#[derive(Debug, Clone, Section)]
pub struct YrConfig {
    /// Whether forecasts, nowcasts and warnings are fetched at all. Switched off, the application needs no
    /// identification and nothing is ever sent to MET.
    #[env("YR_ENABLED", default = true)]
    pub enabled: bool,

    /// The `User-Agent` MET sees: the application's name and a way to reach its owner, such as
    /// an email address or a website. There is no default, because MET bans made-up ones.
    #[env("YR_USER_AGENT")]
    pub user_agent: Option<String>,
}
