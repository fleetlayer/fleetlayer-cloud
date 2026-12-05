//! Events for the listeners: billing and emails listen to them. Each listener decides whether to queue its work. From
//! VisualCI (Apache-2.0, changed: the build and credit events are gone).

/// An agent or a person sent feedback (the API's feedback endpoint, the app's "Ask for something"): the team hears
/// about it by email, once.
#[derive(laravel::event::Event, Clone, Debug)]
pub struct FeedbackReceived {
    pub feedback_id: i64,
}
