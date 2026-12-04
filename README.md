# Fleetlayer cloud

The hosted side of [Fleetlayer](https://fleetlayer.ai). For now it runs the waitlist for hosted Fleetlayer at
https://app.fleetlayer.ai: an email address with a few optional answers, confirmed by email (double opt-in), with a
staff list and CSV export behind sign-in.

It's a Laravel Rust app (`app/`, the `laravel` crate) with a React frontend (`frontend/`), started from
[VisualCI](https://github.com/DocSpring/visualci)'s starter kit: GitHub sign-in, organizations and members, personal
tokens, device sign-in, Stripe billing, a transactional email outbox through Postmark, queued and scheduled jobs with
heartbeats, and tests. See [NOTICE](NOTICE).

- How it's built: [docs/design.md](docs/design.md)
- Deploying: [docs/deploy.md](docs/deploy.md)
- Settings: [docs/environment-variables.md](docs/environment-variables.md) (generated from `app/src/config.rs`)

## License

Apache-2.0: see [LICENSE](LICENSE) and [NOTICE](NOTICE).
