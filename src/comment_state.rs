use octofer::github::{RepositoryId, UserId};
use octofer::octocrab::Octocrab;
use tracing::info;

use crate::messages::{CHECKED, MERGED, MERGED_EXTERNALLY, NOT_MERGEABLE, UNCHECKED};
use crate::octocrab_ext::FastForwardStatus;

/// Pure function computing the body the bot comment should have, given the
/// current facts and the current body. Returns `None` if no update is needed.
pub fn desired_body(status: &FastForwardStatus, current: &str) -> Option<&'static str> {
    let current = current.replace("\r\n", "\n");

    if current == MERGED || current == MERGED_EXTERNALLY {
        return None;
    }

    let desired = match status {
        FastForwardStatus::Merged if current == CHECKED => MERGED,
        FastForwardStatus::Merged => MERGED_EXTERNALLY,
        FastForwardStatus::NotMergeable => NOT_MERGEABLE,
        FastForwardStatus::Mergeable => UNCHECKED,
    };

    (desired != current).then_some(desired)
}

/// Updates all bot comments on a PR so they match the given status.
pub async fn sync_bot_comments(
    client: &Octocrab,
    repo_id: RepositoryId,
    pr_number: u64,
    status: &FastForwardStatus,
    bot_user_id: UserId,
) -> anyhow::Result<()> {
    let issue_handler = client.issues_by_id(repo_id);

    let comments = issue_handler
        .list_comments(pr_number)
        .per_page(100)
        .send()
        .await?;

    for comment in comments {
        if comment.user.id != bot_user_id {
            continue;
        }

        let Some(body) = comment.body.as_deref() else {
            continue;
        };

        if let Some(new_body) = desired_body(status, body) {
            issue_handler.update_comment(comment.id, new_body).await?;
            info!(
                "Updated comment {} on PR {} with: {}",
                comment.id, pr_number, new_body
            );
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_states_never_overwritten() {
        for s in [
            FastForwardStatus::Mergeable,
            FastForwardStatus::Merged,
            FastForwardStatus::NotMergeable,
        ] {
            assert_eq!(desired_body(&s, MERGED), None);
            assert_eq!(desired_body(&s, MERGED_EXTERNALLY), None);
        }
    }

    #[test]
    fn checked_and_merged_is_merged_by_us() {
        assert_eq!(
            desired_body(&FastForwardStatus::Merged, CHECKED),
            Some(MERGED)
        );
    }

    #[test]
    fn other_and_merged_is_external() {
        assert_eq!(
            desired_body(&FastForwardStatus::Merged, UNCHECKED),
            Some(MERGED_EXTERNALLY)
        );
        assert_eq!(
            desired_body(&FastForwardStatus::Merged, NOT_MERGEABLE),
            Some(MERGED_EXTERNALLY)
        );
    }

    #[test]
    fn not_mergeable() {
        assert_eq!(
            desired_body(&FastForwardStatus::NotMergeable, UNCHECKED),
            Some(NOT_MERGEABLE)
        );
        assert_eq!(
            desired_body(&FastForwardStatus::NotMergeable, NOT_MERGEABLE),
            None
        );
    }

    #[test]
    fn mergeable() {
        assert_eq!(
            desired_body(&FastForwardStatus::Mergeable, NOT_MERGEABLE),
            Some(UNCHECKED)
        );
        assert_eq!(
            desired_body(&FastForwardStatus::Mergeable, "junk"),
            Some(UNCHECKED)
        );
        assert_eq!(desired_body(&FastForwardStatus::Mergeable, UNCHECKED), None);
    }

    #[test]
    fn crlf_is_normalized() {
        let crlf = UNCHECKED.replace('\n', "\r\n");
        assert_eq!(desired_body(&FastForwardStatus::Mergeable, &crlf), None);
        let crlf = CHECKED.replace('\n', "\r\n");
        assert_eq!(
            desired_body(&FastForwardStatus::Merged, &crlf),
            Some(MERGED)
        );
        let crlf = MERGED_EXTERNALLY.replace('\n', "\r\n");
        assert_eq!(desired_body(&FastForwardStatus::Mergeable, &crlf), None);
    }
}
