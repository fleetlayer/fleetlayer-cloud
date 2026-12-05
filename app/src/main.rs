use std::process::ExitCode;

fn main() -> ExitCode {
    // First, so Sentry's panic hook is in place before the framework's; kept until the process ends, which sends what's
    // queued.
    let _sentry = app::reporting::init();
    app::configure().run()
}
