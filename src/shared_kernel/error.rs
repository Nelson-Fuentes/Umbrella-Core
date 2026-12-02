#[derive(Debug, Eq, PartialEq, thiserror::Error)]
pub enum DomainError {
    #[error("Identificador inválido para {0}")]
    InvalidIdentifier(&'static str),
}
