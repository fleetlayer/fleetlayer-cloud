//! What runs only in development (`APP_ENV` `local` or `testing`): the development sign-in, and the stand-ins the
//! end-to-end tests point the app at in place of outside services (e2e/fakes).

/// Whether `env` is a development one (`local` or `testing`): where the development sign-in and the end-to-end tests'
/// stand-ins for outside services may run.
#[must_use]
pub fn development(env: &laravel::config::app::Environment) -> bool {
    use laravel::config::app::Environment;
    matches!(env, Environment::Local | Environment::Testing)
}

/// A setting that points the app at a stand-in for an outside service, for the end-to-end tests: set anywhere but
/// development, the app refuses to boot, saying `why`.
///
/// # Errors
/// When `value` is set and `env` isn't development.
pub fn development_only(
    name: &str,
    value: Option<&str>,
    env: &laravel::config::app::Environment,
    why: &str,
) -> laravel::Result<()> {
    if value.is_some_and(|v| !v.trim().is_empty()) && !development(env) {
        return Err(laravel::Error::msg(format!(
            "{name} is set with APP_ENV={}: {why}, so it runs only in local or testing. Remove it from the environment.",
            env.as_str()
        )));
    }
    Ok(())
}
