//! Events for the listeners: billing and emails listen to them. Each listener decides whether to queue its work. From
//! VisualCI (Apache-2.0, changed: the build events are gone).

/// Credits were spent: billing may reload a pack (Team, automatic packs) and notices may go out.
#[derive(laravel::event::Event, Clone, Debug)]
pub struct CreditsSpent {
    pub organization_id: i64,
}

/// An organization has no credits left for what it's about to use. Its listeners run before the usage is refused:
/// billing tries an automatic reload, and the caller checks the credits again afterwards.
#[derive(laravel::event::Event, Clone, Debug)]
pub struct CreditsRanOut {
    pub organization_id: i64,
}

/// An agent or a person sent feedback (the API's feedback endpoint, the app's "Ask for something"): the team hears
/// about it by email, once.
#[derive(laravel::event::Event, Clone, Debug)]
pub struct FeedbackReceived {
    pub feedback_id: i64,
}
