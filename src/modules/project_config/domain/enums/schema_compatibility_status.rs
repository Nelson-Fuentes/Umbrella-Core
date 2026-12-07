#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaCompatibilityStatus {
    Unconfigured,
    UpToDate,
    NeedsUpgrade,
    ToolOutdated,
}
