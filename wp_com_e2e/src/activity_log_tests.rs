use crate::context::TestContext;
use libtest_mimic::Trial;
use std::sync::Arc;
use wp_api::wp_com::activity_log::{
    ActivityLogGroupCountsParams, ActivityLogParams, activity_log_content_styled_runs,
};

pub fn tests(ctx: Arc<TestContext>) -> Vec<Trial> {
    let site_id = ctx.site_id;

    vec![
        // Every entry on the page reads, and its text turns into runs that cover it exactly.
        Trial::test("activity_log::list_and_render", {
            let ctx = Arc::clone(&ctx);
            move || {
                ctx.runtime.block_on(async {
                    let page = ctx
                        .client
                        .activity_log()
                        .list(
                            &site_id,
                            &ActivityLogParams {
                                number: Some(100),
                                ..Default::default()
                            },
                        )
                        .await
                        .map_err(|e| e.to_string())?
                        .data;

                    if let Some(unreadable) = page.unreadable_activities.first() {
                        return Err(format!(
                            "{} of {} activities couldn't be read, the first because: {}",
                            page.unreadable_activities.len(),
                            page.activities.len() + page.unreadable_activities.len(),
                            unreadable.error
                        )
                        .into());
                    }
                    for activity in &page.activities {
                        let Some(content) = &activity.content else {
                            continue;
                        };
                        let runs = activity_log_content_styled_runs(content);
                        let text: String = runs.iter().map(|run| run.text.as_str()).collect();
                        if text != content.text {
                            return Err(format!(
                                "The runs of activity {} don't spell its text",
                                activity.activity_id
                            )
                            .into());
                        }
                        let mut offset = 0;
                        for run in &runs {
                            if run.utf16_offset != offset {
                                return Err(format!(
                                    "The runs of activity {} leave a gap at {offset}",
                                    activity.activity_id
                                )
                                .into());
                            }
                            offset += run.utf16_length;
                        }
                    }
                    Ok(())
                })
            }
        }),
        Trial::test("activity_log::group_counts", {
            let ctx = Arc::clone(&ctx);
            move || {
                ctx.runtime.block_on(async {
                    ctx.client
                        .activity_log()
                        .group_counts(&site_id, &ActivityLogGroupCountsParams::default())
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(())
                })
            }
        }),
    ]
}
