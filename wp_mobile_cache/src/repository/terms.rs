use crate::{
    DbTable, SqliteDbError,
    db_types::{
        db_site::DbSite,
        helpers::get_optional_id,
        row_ext::RowExt,
        terms::{DbTerm, TermViewContextColumn},
    },
    repository::{QueryExecutor, TransactionManager},
};
use rusqlite::Row;
use std::collections::{HashMap, HashSet};
use wp_api::{
    taxonomies::TaxonomyType,
    terms::{AnyTermWithViewContext, TermId},
};

/// Stores categories, tags and other terms, so their names can be shown offline.
pub struct TermRepository;

impl TermRepository {
    pub const fn table() -> DbTable {
        DbTable::TermsViewContext
    }

    /// Inserts or updates `terms` for `site` in one transaction, and returns how many rows changed.
    ///
    /// A term that is already stored with the same values is not written, so observers of the
    /// table hear only about real changes.
    pub fn upsert_batch(
        &self,
        transaction_manager: &mut impl TransactionManager,
        site: &DbSite,
        terms: &[AnyTermWithViewContext],
    ) -> Result<usize, SqliteDbError> {
        if terms.is_empty() {
            return Ok(0);
        }

        let sql = format!(
            r#"
            INSERT INTO {} (db_site_id, id, taxonomy, name, slug, parent, description, link)
            VALUES (:db_site_id, :id, :taxonomy, :name, :slug, :parent, :description, :link)
            ON CONFLICT(db_site_id, taxonomy, id) DO UPDATE SET
                name = excluded.name,
                slug = excluded.slug,
                parent = excluded.parent,
                description = excluded.description,
                link = excluded.link
            WHERE name IS NOT excluded.name
                OR slug IS NOT excluded.slug
                OR parent IS NOT excluded.parent
                OR description IS NOT excluded.description
                OR link IS NOT excluded.link
            "#,
            Self::table().table_name()
        );

        let tx = transaction_manager.transaction()?;
        let mut changed = 0;
        {
            let mut stmt = tx.prepare(&sql)?;
            for term in terms {
                changed += stmt.execute(rusqlite::named_params! {
                    ":db_site_id": site.row_id,
                    ":id": term.id.0,
                    ":taxonomy": term.taxonomy.to_string(),
                    ":name": term.name,
                    ":slug": term.slug,
                    ":parent": term.parent.map(|parent| parent.0),
                    ":description": term.description,
                    ":link": term.link,
                })?;
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Returns the stored terms of `taxonomy` among `ids`, in the order of `ids`.
    ///
    /// IDs with no stored term are left out, and a repeated ID returns its term once.
    /// Use [`Self::missing_ids`] to find out which IDs those are.
    pub fn select_by_ids(
        &self,
        executor: &impl QueryExecutor,
        site: &DbSite,
        taxonomy: &TaxonomyType,
        ids: &[TermId],
    ) -> Result<Vec<DbTerm>, SqliteDbError> {
        let ids = unique_in_order(ids);
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let placeholders = vec!["?"; ids.len()].join(", ");
        let sql = format!(
            "SELECT * FROM {} WHERE db_site_id = ? AND taxonomy = ? AND id IN ({})",
            Self::table().table_name(),
            placeholders
        );
        let mut params: Vec<Box<dyn rusqlite::ToSql>> =
            vec![Box::new(site.row_id), Box::new(taxonomy.to_string())];
        params.extend(
            ids.iter()
                .map(|id| Box::new(id.0) as Box<dyn rusqlite::ToSql>),
        );
        let params_refs: Vec<_> = params.iter().map(|p| p.as_ref()).collect();

        let mut stmt = executor.prepare(&sql)?;
        let mut by_id: HashMap<TermId, DbTerm> = stmt
            .query_map(params_refs.as_slice(), |row| {
                term_from_row(row).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
            })?
            .map(|term| term.map(|term| (term.id, term)))
            .collect::<Result<_, _>>()?;

        Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
    }

    /// Returns the IDs among `ids` that have no stored term of `taxonomy`, in the order of `ids`.
    pub fn missing_ids(
        &self,
        executor: &impl QueryExecutor,
        site: &DbSite,
        taxonomy: &TaxonomyType,
        ids: &[TermId],
    ) -> Result<Vec<TermId>, SqliteDbError> {
        let found: HashSet<TermId> = self
            .select_by_ids(executor, site, taxonomy, ids)?
            .into_iter()
            .map(|term| term.id)
            .collect();
        Ok(unique_in_order(ids)
            .into_iter()
            .filter(|id| !found.contains(id))
            .collect())
    }

    /// Returns the IDs of every stored term of `taxonomy` for `site`, in ascending order.
    pub fn stored_ids(
        &self,
        executor: &impl QueryExecutor,
        site: &DbSite,
        taxonomy: &TaxonomyType,
    ) -> Result<Vec<TermId>, SqliteDbError> {
        let sql = format!(
            "SELECT id FROM {} WHERE db_site_id = ? AND taxonomy = ? ORDER BY id",
            Self::table().table_name()
        );
        let mut stmt = executor.prepare(&sql)?;
        let ids = stmt
            .query_map(
                rusqlite::params![site.row_id, taxonomy.to_string()],
                |row| row.get(0).map(TermId),
            )?
            .collect::<Result<_, _>>()?;
        Ok(ids)
    }

    /// Deletes the stored terms of `taxonomy` with `ids`, and returns how many rows were deleted.
    pub fn delete_by_ids(
        &self,
        executor: &impl QueryExecutor,
        site: &DbSite,
        taxonomy: &TaxonomyType,
        ids: &[TermId],
    ) -> Result<usize, SqliteDbError> {
        let ids = unique_in_order(ids);
        if ids.is_empty() {
            return Ok(0);
        }
        let sql = format!(
            "DELETE FROM {} WHERE db_site_id = ? AND taxonomy = ? AND id IN ({})",
            Self::table().table_name(),
            vec!["?"; ids.len()].join(", ")
        );
        let mut params: Vec<Box<dyn rusqlite::ToSql>> =
            vec![Box::new(site.row_id), Box::new(taxonomy.to_string())];
        params.extend(
            ids.iter()
                .map(|id| Box::new(id.0) as Box<dyn rusqlite::ToSql>),
        );
        let params_refs: Vec<_> = params.iter().map(|p| p.as_ref()).collect();
        executor.execute(&sql, params_refs.as_slice())
    }

    /// Returns the IDs of the stored terms of `taxonomy` whose parent is one of `parent_ids`,
    /// leaving out `parent_ids` themselves.
    pub fn child_ids(
        &self,
        executor: &impl QueryExecutor,
        site: &DbSite,
        taxonomy: &TaxonomyType,
        parent_ids: &[TermId],
    ) -> Result<Vec<TermId>, SqliteDbError> {
        let parent_ids = unique_in_order(parent_ids);
        if parent_ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = vec!["?"; parent_ids.len()].join(", ");
        let sql = format!(
            "SELECT id FROM {} WHERE db_site_id = ? AND taxonomy = ? AND parent IN ({placeholders}) AND id NOT IN ({placeholders}) ORDER BY id",
            Self::table().table_name(),
        );
        let mut params: Vec<Box<dyn rusqlite::ToSql>> =
            vec![Box::new(site.row_id), Box::new(taxonomy.to_string())];
        for _ in 0..2 {
            params.extend(
                parent_ids
                    .iter()
                    .map(|id| Box::new(id.0) as Box<dyn rusqlite::ToSql>),
            );
        }
        let params_refs: Vec<_> = params.iter().map(|p| p.as_ref()).collect();
        let mut stmt = executor.prepare(&sql)?;
        let ids = stmt
            .query_map(params_refs.as_slice(), |row| row.get(0).map(TermId))?
            .collect::<Result<_, _>>()?;
        Ok(ids)
    }
}

/// Records when each site's stored terms were last refreshed in full.
pub struct TermRefreshRepository;

impl TermRefreshRepository {
    pub const fn table() -> DbTable {
        DbTable::TermRefreshes
    }

    /// Returns when the last full refresh of `site`'s terms succeeded, in Unix seconds, or `None`
    /// if none has.
    pub fn last_full_refresh_at(
        &self,
        executor: &impl QueryExecutor,
        site: &DbSite,
    ) -> Result<Option<i64>, SqliteDbError> {
        let sql = format!(
            "SELECT last_full_refresh_at FROM {} WHERE db_site_id = ?",
            Self::table().table_name()
        );
        let mut stmt = executor.prepare(&sql)?;
        let mut rows = stmt.query_map([site.row_id], |row| row.get(0))?;
        Ok(rows.next().transpose()?)
    }

    /// Records that a full refresh of `site`'s terms succeeded at `unix_seconds`.
    pub fn set_last_full_refresh_at(
        &self,
        executor: &impl QueryExecutor,
        site: &DbSite,
        unix_seconds: i64,
    ) -> Result<(), SqliteDbError> {
        let sql = format!(
            "INSERT INTO {} (db_site_id, last_full_refresh_at) VALUES (?, ?) \
             ON CONFLICT(db_site_id) DO UPDATE SET last_full_refresh_at = excluded.last_full_refresh_at",
            Self::table().table_name()
        );
        executor.execute(&sql, rusqlite::params![site.row_id, unix_seconds])?;
        Ok(())
    }
}

fn unique_in_order(ids: &[TermId]) -> Vec<TermId> {
    let mut seen = HashSet::new();
    ids.iter().copied().filter(|id| seen.insert(*id)).collect()
}

fn term_from_row(row: &Row) -> Result<DbTerm, SqliteDbError> {
    use TermViewContextColumn as Col;

    Ok(DbTerm {
        row_id: row.get_column(Col::Rowid)?,
        db_site_id: row.get_column(Col::DbSiteId)?,
        id: TermId(row.get_column(Col::Id)?),
        taxonomy: row.get_column::<String, _>(Col::Taxonomy)?.into(),
        name: row.get_column(Col::Name)?,
        slug: row.get_column(Col::Slug)?,
        parent: get_optional_id(row, Col::Parent)?,
        description: row.get_column(Col::Description)?,
        link: row.get_column(Col::Link)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MigrationManager,
        db_types::{row_ext::ColumnIndex, self_hosted_site::SelfHostedSite},
        repository::sites::SiteRepository,
        test_fixtures::{create_random_test_site, get_table_column_names},
    };
    use rusqlite::Connection;
    use std::sync::{Arc, Mutex};

    fn setup_db() -> (Connection, DbSite) {
        let mut conn = Connection::open_in_memory().expect("open in-memory db");
        MigrationManager::new(&conn)
            .expect("migration manager")
            .perform_migrations()
            .expect("migrations");
        let db_site = SiteRepository
            .upsert_self_hosted_site(
                &mut conn,
                &SelfHostedSite {
                    url: "https://test.local".into(),
                    api_root: "https://test.local/wp-json".into(),
                },
            )
            .expect("upsert site")
            .db_site;
        (conn, db_site)
    }

    fn tag(id: i64, name: &str) -> AnyTermWithViewContext {
        AnyTermWithViewContext {
            id: TermId(id),
            count: 1,
            description: String::new(),
            link: format!("https://test.local/tag/{id}"),
            name: name.to_string(),
            slug: format!("tag-{id}"),
            taxonomy: TaxonomyType::PostTag,
            parent: None,
        }
    }

    fn category(id: i64, name: &str, parent: i64) -> AnyTermWithViewContext {
        AnyTermWithViewContext {
            id: TermId(id),
            count: 3,
            description: "A category".to_string(),
            link: format!("https://test.local/category/{id}"),
            name: name.to_string(),
            slug: format!("category-{id}"),
            taxonomy: TaxonomyType::Category,
            parent: Some(TermId(parent)),
        }
    }

    fn ids(ids: &[i64]) -> Vec<TermId> {
        ids.iter().map(|id| TermId(*id)).collect()
    }

    fn assert_stored_as(stored: &DbTerm, term: &AnyTermWithViewContext, site: &DbSite) {
        assert_eq!(stored.db_site_id, site.row_id);
        assert_eq!(stored.id, term.id);
        assert_eq!(stored.taxonomy, term.taxonomy);
        assert_eq!(stored.name, term.name);
        assert_eq!(stored.slug, term.slug);
        assert_eq!(stored.parent, term.parent);
        assert_eq!(stored.description, term.description);
        assert_eq!(stored.link, term.link);
    }

    /// Records the table of every row SQLite reports as written.
    fn record_writes(conn: &Connection) -> Arc<Mutex<Vec<String>>> {
        let seen: Arc<Mutex<Vec<String>>> = Default::default();
        let sink = seen.clone();
        conn.update_hook(Some(
            move |_: rusqlite::hooks::Action, _: &str, table: &str, _: i64| {
                sink.lock().unwrap().push(table.to_string());
            },
        ))
        .unwrap();
        seen
    }

    #[test]
    fn test_term_view_context_column_enum_matches_schema() {
        use TermViewContextColumn::*;

        let (conn, _site) = setup_db();
        let columns = get_table_column_names(&conn, "terms_view_context");

        assert_eq!(columns[Rowid.as_index()], "rowid");
        assert_eq!(columns[DbSiteId.as_index()], "db_site_id");
        assert_eq!(columns[Id.as_index()], "id");
        assert_eq!(columns[Taxonomy.as_index()], "taxonomy");
        assert_eq!(columns[Name.as_index()], "name");
        assert_eq!(columns[Slug.as_index()], "slug");
        assert_eq!(columns[Parent.as_index()], "parent");
        assert_eq!(columns[Description.as_index()], "description");
        assert_eq!(columns[Link.as_index()], "link");
        assert_eq!(columns.len(), Link.as_index() + 1);
    }

    #[test]
    fn test_upsert_then_select_round_trips_terms_with_encoded_names() {
        let (mut conn, site) = setup_db();
        let encoded = tag(1, "Tom &amp; Jerry");
        let child = category(2, "Recipes", 7);
        let top_level = category(3, "News", 0);

        let changed = TermRepository
            .upsert_batch(
                &mut conn,
                &site,
                &[
                    tag(1, "Tom &amp; Jerry"),
                    category(2, "Recipes", 7),
                    category(3, "News", 0),
                ],
            )
            .unwrap();
        assert_eq!(changed, 3);

        let tags = TermRepository
            .select_by_ids(&conn, &site, &TaxonomyType::PostTag, &ids(&[1]))
            .unwrap();
        assert_eq!(tags.len(), 1);
        assert_stored_as(&tags[0], &encoded, &site);

        let categories = TermRepository
            .select_by_ids(&conn, &site, &TaxonomyType::Category, &ids(&[3, 2]))
            .unwrap();
        assert_eq!(categories.len(), 2);
        assert_stored_as(&categories[0], &top_level, &site);
        assert_stored_as(&categories[1], &child, &site);
    }

    #[test]
    fn test_select_by_ids_skips_missing_and_repeated_ids() {
        let (mut conn, site) = setup_db();
        TermRepository
            .upsert_batch(&mut conn, &site, &[tag(1, "One"), tag(2, "Two")])
            .unwrap();

        let found = TermRepository
            .select_by_ids(&conn, &site, &TaxonomyType::PostTag, &ids(&[2, 9, 1, 2]))
            .unwrap();

        let names: Vec<_> = found.iter().map(|term| term.name.as_str()).collect();
        assert_eq!(names, ["Two", "One"]);
    }

    #[test]
    fn test_select_and_missing_ids_handle_an_empty_list() {
        let (conn, site) = setup_db();

        assert!(
            TermRepository
                .select_by_ids(&conn, &site, &TaxonomyType::PostTag, &[])
                .unwrap()
                .is_empty()
        );
        assert!(
            TermRepository
                .missing_ids(&conn, &site, &TaxonomyType::PostTag, &[])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn test_missing_ids_is_scoped_to_taxonomy_and_site() {
        let (mut conn, site) = setup_db();
        let other_site = create_random_test_site(&mut conn);
        TermRepository
            .upsert_batch(&mut conn, &site, &[tag(1, "One"), category(2, "Two", 0)])
            .unwrap();
        TermRepository
            .upsert_batch(&mut conn, &other_site, &[tag(3, "Three")])
            .unwrap();

        let missing = TermRepository
            .missing_ids(&conn, &site, &TaxonomyType::PostTag, &ids(&[1, 2, 3, 1]))
            .unwrap();

        // 2 is a category, and 3 belongs to the other site.
        assert_eq!(missing, ids(&[2, 3]));
    }

    #[test]
    fn test_upserting_an_unchanged_term_writes_nothing() {
        let (mut conn, site) = setup_db();
        TermRepository
            .upsert_batch(&mut conn, &site, &[tag(1, "One"), category(2, "Two", 0)])
            .unwrap();
        let writes = record_writes(&conn);

        // A new `count` alone is not stored, so it doesn't count as a change.
        let mut recounted = [tag(1, "One"), category(2, "Two", 0)];
        recounted[0].count = 40;
        let changed = TermRepository
            .upsert_batch(&mut conn, &site, &recounted)
            .unwrap();

        assert_eq!(changed, 0);
        assert!(writes.lock().unwrap().is_empty());
    }

    #[test]
    fn test_upserting_a_renamed_term_updates_only_that_row() {
        let (mut conn, site) = setup_db();
        TermRepository
            .upsert_batch(&mut conn, &site, &[tag(1, "One"), tag(2, "Two")])
            .unwrap();
        let writes = record_writes(&conn);

        let changed = TermRepository
            .upsert_batch(&mut conn, &site, &[tag(1, "Uno"), tag(2, "Two")])
            .unwrap();

        assert_eq!(changed, 1);
        assert_eq!(*writes.lock().unwrap(), ["terms_view_context"]);
        let renamed = TermRepository
            .select_by_ids(&conn, &site, &TaxonomyType::PostTag, &ids(&[1]))
            .unwrap();
        assert_eq!(renamed[0].name, "Uno");
    }

    #[test]
    fn test_stored_ids_lists_one_taxonomy_of_one_site() {
        let (mut conn, site) = setup_db();
        let other_site = create_random_test_site(&mut conn);
        TermRepository
            .upsert_batch(
                &mut conn,
                &site,
                &[tag(5, "Five"), tag(1, "One"), category(2, "Two", 0)],
            )
            .unwrap();
        TermRepository
            .upsert_batch(&mut conn, &other_site, &[tag(3, "Three")])
            .unwrap();

        let stored = TermRepository
            .stored_ids(&conn, &site, &TaxonomyType::PostTag)
            .unwrap();

        assert_eq!(stored, ids(&[1, 5]));
    }

    #[test]
    fn test_delete_by_ids_deletes_only_the_given_terms() {
        let (mut conn, site) = setup_db();
        let other_site = create_random_test_site(&mut conn);
        TermRepository
            .upsert_batch(
                &mut conn,
                &site,
                &[tag(1, "One"), tag(2, "Two"), category(1, "Cat", 0)],
            )
            .unwrap();
        TermRepository
            .upsert_batch(&mut conn, &other_site, &[tag(1, "Other one")])
            .unwrap();

        let deleted = TermRepository
            .delete_by_ids(&conn, &site, &TaxonomyType::PostTag, &ids(&[1, 9, 1]))
            .unwrap();

        assert_eq!(deleted, 1);
        assert_eq!(
            TermRepository
                .stored_ids(&conn, &site, &TaxonomyType::PostTag)
                .unwrap(),
            ids(&[2])
        );
        // The category with the same ID and the other site's tag are kept.
        assert_eq!(
            TermRepository
                .stored_ids(&conn, &site, &TaxonomyType::Category)
                .unwrap(),
            ids(&[1])
        );
        assert_eq!(
            TermRepository
                .stored_ids(&conn, &other_site, &TaxonomyType::PostTag)
                .unwrap(),
            ids(&[1])
        );
        assert_eq!(
            TermRepository
                .delete_by_ids(&conn, &site, &TaxonomyType::PostTag, &[])
                .unwrap(),
            0
        );
    }

    #[test]
    fn test_child_ids_lists_direct_children_of_one_site() {
        let (mut conn, site) = setup_db();
        let other_site = create_random_test_site(&mut conn);
        TermRepository
            .upsert_batch(
                &mut conn,
                &site,
                &[
                    category(1, "Travel", 0),
                    category(2, "Europe", 1),
                    category(3, "France", 2),
                    category(4, "Spain", 2),
                    category(5, "Food", 0),
                ],
            )
            .unwrap();
        TermRepository
            .upsert_batch(&mut conn, &other_site, &[category(9, "Other", 2)])
            .unwrap();

        let children = |parents: &[i64]| {
            TermRepository
                .child_ids(&conn, &site, &TaxonomyType::Category, &ids(parents))
                .unwrap()
        };

        assert_eq!(children(&[2]), ids(&[3, 4]));
        // Grandchildren aren't listed, nor a parent that is a child of another listed parent.
        assert_eq!(children(&[1, 2]), ids(&[3, 4]));
        assert_eq!(children(&[5]), ids(&[]));
        assert_eq!(children(&[]), ids(&[]));
    }

    #[test]
    fn test_last_full_refresh_at_is_stored_per_site() {
        let (mut conn, site) = setup_db();
        let other_site = create_random_test_site(&mut conn);
        assert_eq!(
            TermRefreshRepository
                .last_full_refresh_at(&conn, &site)
                .unwrap(),
            None
        );

        TermRefreshRepository
            .set_last_full_refresh_at(&conn, &site, 100)
            .unwrap();
        TermRefreshRepository
            .set_last_full_refresh_at(&conn, &site, 200)
            .unwrap();

        assert_eq!(
            TermRefreshRepository
                .last_full_refresh_at(&conn, &site)
                .unwrap(),
            Some(200)
        );
        assert_eq!(
            TermRefreshRepository
                .last_full_refresh_at(&conn, &other_site)
                .unwrap(),
            None
        );
    }

    #[test]
    fn test_deleting_a_site_deletes_its_terms() {
        let (mut conn, site) = setup_db();
        TermRepository
            .upsert_batch(&mut conn, &site, &[tag(1, "One")])
            .unwrap();
        TermRefreshRepository
            .set_last_full_refresh_at(&conn, &site, 100)
            .unwrap();

        assert!(SiteRepository.delete_site(&mut conn, &site).unwrap());

        for table in ["terms_view_context", "term_refreshes"] {
            let remaining: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(remaining, 0, "{table}");
        }
    }
}
