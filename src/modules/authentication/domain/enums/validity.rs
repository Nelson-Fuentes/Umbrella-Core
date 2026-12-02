use time::OffsetDateTime;

pub(crate) enum Validity {
    Valid { expires_at: Option<OffsetDateTime> },
    Invalid,
}
