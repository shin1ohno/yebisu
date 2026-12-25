/// Why there is nothing to show. No variant names a file of the repository.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    // keep-sorted start
    #[error("git failed while {0}")]
    Failed(&'static str),
    #[error("the comparison was interrupted")]
    Interrupted,
    #[error("cannot prepare the comparison: {0}")]
    Io(#[from] std::io::Error),
    #[error("git is not installed")]
    NoGit,
    #[error("the folder is not in a Git working tree")]
    NoRepository,
    #[error("git took too long")]
    Timeout,
    #[error("the repository is too large to compare")]
    TooLarge,
    // keep-sorted end
}
