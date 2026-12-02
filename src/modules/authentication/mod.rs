pub(crate) mod application;
pub(crate) mod domain;
pub(crate) mod infrastructure;

#[cfg(test)]
#[path = "../../../tests/common/mod.rs"]
pub(crate) mod common;
#[cfg(test)]
#[path = "../../../tests/authentication_github_device_flow/mod.rs"]
mod github_device_flow_tests;
#[cfg(test)]
#[path = "../../../tests/authentication_github_profile/mod.rs"]
mod github_profile_tests;
#[cfg(test)]
#[path = "../../../tests/authentication_provider_agnostic/mod.rs"]
mod provider_agnostic_tests;
#[cfg(test)]
#[path = "../../../tests/authentication_session_lifecycle/mod.rs"]
mod session_lifecycle_tests;

pub use application::{
    dto::{
        CoreErrorView, LoginChallengeView, PollOutcomeView, ProviderView, SessionEventView,
        SessionView, UserView,
    },
    ports::{LoginPort, SessionEvents, SessionEventsError, SessionPort, SessionQueryPort},
};
