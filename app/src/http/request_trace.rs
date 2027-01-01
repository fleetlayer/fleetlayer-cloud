//! Each request's own Sentry trace (sc-13509). With performance tracing off (`reporting.rs`), an event takes its trace
//! from the scope's propagation context, which Sentry makes once per process: every report from a process carried one
//! trace and span, so separate requests looked like one (FLEETLAYER-CLOUD-SERVER-3 to -7, two days apart, one trace).
//! Each request now runs under its own hub with a fresh trace, so events from one request share a trace and no others
//! do. Nothing leaves with it: no trace headers go to other hosts (the propagation context is untouched).

use std::sync::Arc;

use laravel::http::{Next, Request, Response, middleware};
use sentry::protocol::{SpanId, TraceContext, TraceId};
use sentry::{Hub, SentryFutureExt};

/// A hub for one request: the process's client and scope, with a trace of its own.
#[must_use]
pub fn hub_for_request(parent: &Arc<Hub>) -> Arc<Hub> {
    let hub = Arc::new(Hub::new_from_top(parent));
    hub.configure_scope(|scope| {
        let trace = TraceContext { trace_id: TraceId::default(), span_id: SpanId::default(), ..Default::default() };
        scope.set_context("trace", trace);
    });
    hub
}

/// Global middleware: runs the request under its own hub, when Sentry is on.
#[middleware]
pub async fn request_trace(request: Request, next: Next) -> Response {
    if !crate::reporting::enabled() {
        return next.run(request).await;
    }
    next.run(request).bind_hub(hub_for_request(&Hub::current())).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentry::protocol::{Context, Event};

    fn trace_of(hub: &Hub) -> (TraceId, SpanId) {
        let mut out = None;
        hub.configure_scope(|scope| {
            let event = scope.apply_to_event(Event::default()).expect("kept");
            if let Some(Context::Trace(t)) = event.contexts.get("trace") {
                out = Some((t.trace_id, t.span_id));
            }
        });
        out.expect("a trace")
    }

    #[test]
    fn two_requests_get_different_traces_and_one_request_keeps_its_own() {
        let process = Hub::current();
        let (a, b) = (hub_for_request(&process), hub_for_request(&process));
        assert_ne!(trace_of(&a).0, trace_of(&b).0);
        assert_ne!(trace_of(&a).0, trace_of(&process).0, "not the process's shared trace");
        assert_eq!(trace_of(&a), trace_of(&a), "every event of one request shares its trace");
    }
}
