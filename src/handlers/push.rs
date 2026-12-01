use anyhow::Context as AnyhowContext;
use octofer::github::webhook_events::WebhookEventPayload;
use octofer::{Context, octocrab::params::State};
use std::sync::Arc;
use tracing::{info, warn};

use crate::AppData;
use crate::comment_state::sync_bot_comments;
use crate::octocrab_ext::OctocrabExt;

pub async fn push_handler(context: Context, extra: Arc<AppData>) -> anyhow::Result<()> {
    info!("Received push event");

    let event = match context.event() {
        Some(event) => event,
        None => {
            warn!("No event found in context");
            return Ok(());
        }
    };

    let payload = match &event.specific {
        WebhookEventPayload::Push(payload) => payload,
        _ => return Ok(()), // Not a push event
    };

    let push_ref = payload.r#ref.as_str();

    let repo = event
        .repository
        .as_ref()
        .context("Repository information missing from event")?;

    let name = repo.name.as_str();
    let owner = repo
        .owner
        .as_ref()
        .context("Owner information missing from repository")?
        .login
        .as_str();

    info!("Push to: {owner}/{name}:{push_ref}");

    let Some(branch) = push_ref.strip_prefix("refs/heads/") else {
        info!("Push ref {push_ref} is not a branch, ignoring");
        return Ok(());
    };

    let client = match context.installation_client().await? {
        Some(client) => client,
        None => {
            info!(
                "No installation client available for push to: {} by {}",
                name, owner
            );
            return Ok(());
        }
    };

    // Fetch all open PRs matching the pushed ref (as base or head)
    let pulls_matching_base_ref = client
        .pulls(owner, name)
        .list()
        .state(State::Open)
        .base(branch)
        .per_page(100)
        .send()
        .await?;

    let pulls_matching_head_ref = client
        .pulls(owner, name)
        .list()
        .state(State::Open)
        .head(format!("{owner}:{branch}"))
        .per_page(100)
        .send()
        .await?;

    // Process all matching PRs
    for pr in pulls_matching_base_ref
        .into_iter()
        .chain(pulls_matching_head_ref)
    {
        info!("Processing pull request: {}", pr.number);

        let status = client.fast_forward_mergeable(owner, name, &pr).await?;
        sync_bot_comments(&client, repo.id, pr.number, &status, extra.bot_user_id).await?;
    }

    Ok(())
}
