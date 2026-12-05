use libtest_mimic::Trial;
use std::sync::Arc;
use wp_api::{
    posts::PostId,
    wp_com::{WpComSiteId, sites::SitesListParams, stats_emails_summary::StatsEmailsSummaryParams},
};

use crate::context::TestContext;

pub fn tests(ctx: Arc<TestContext>) -> Vec<Trial> {
    let mut trials = vec![];

    // Pre-fetch sites during test collection
    let sites_result = ctx
        .runtime
        .block_on(async { ctx.client.sites().get(&SitesListParams::default()).await });

    if let Ok(response) = sites_result {
        let sites = response.data.sites;

        for site in &sites {
            let site_id = site.id;

            trials.push(Trial::test(
                format!("email_opens::get_stats_email_opens::{}", site_id),
                {
                    let ctx = Arc::clone(&ctx);
                    move || {
                        // The endpoint is only meaningful for a post that went
                        // out by email, so borrow one from the site's emails
                        // summary. Resolving it here rather than during
                        // collection keeps the lookup off unrelated test runs.
                        let Some(post_id) = emailed_post(&ctx, &site_id) else {
                            return Ok(());
                        };

                        ctx.runtime.block_on(async {
                            ctx.client
                                .stats_email_opens()
                                .get_stats_email_opens(&site_id, &post_id)
                                .await
                                .map_err(|e| e.to_string())?;
                            Ok(())
                        })
                    }
                },
            ));
        }
    }

    trials
}

/// The most recent post the site sent out by email, or `None` for a site that
/// has never sent one — or that doesn't report email stats at all.
fn emailed_post(ctx: &TestContext, site_id: &WpComSiteId) -> Option<PostId> {
    let response = ctx.runtime.block_on(async {
        ctx.client
            .stats_emails_summary()
            .get_stats_emails_summary(site_id, &StatsEmailsSummaryParams::default())
            .await
    });

    response
        .ok()?
        .data
        .posts
        .first()
        .map(|post| PostId(post.id as i64))
}
