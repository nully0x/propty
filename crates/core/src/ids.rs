use uuid::Uuid;

macro_rules! ids {
    ($($name:ident),* $(,)?) => {
        $(
            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
            pub struct $name(pub Uuid);
        )*
    };
}

ids!(
    UserId,
    WorkspaceId,
    MembershipId,
    InvitationId,
    SessionId,
    ScopeId,
    ProjectId,
    MilestoneId,
    ProgressUpdateId,
    MediaAttachmentId,
    TransactionId,
    TransactionEventId,
    AssetId,
    AssetDocumentId,
    ImportBatchId,
    LeaseId,
);
