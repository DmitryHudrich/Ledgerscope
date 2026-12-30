use std::io;

use application::{
    account::StoreError,
    registry::{Category, CategoryStore},
};
use domain::registry::{CategoryId, CategoryName, CategorySlug};
use sqlx::{AssertSqlSafe, postgres::PgRow};
use uuid::Uuid;

use crate::{
    pg::{QueryExt, RowExt, corrupt, failed},
    registry::PgRegistry,
};

fn category_of(row: &PgRow) -> Result<Category, io::Error> {
    let slug: String = row.got("slug")?;
    let name: String = row.got("name")?;
    Ok(Category {
        id: CategoryId::from_uuid(row.got("id")?),
        slug: CategorySlug::parse(&slug).map_err(|_| corrupt("category slug"))?,
        name: CategoryName::parse(&name).map_err(|_| corrupt("category name"))?,
        parent: row
            .got::<Option<Uuid>>("parent_id")?
            .map(CategoryId::from_uuid),
        default_risk: row.parsed("default_risk")?,
        created_at: row.got("created_at")?,
        updated_at: row.got("updated_at")?,
    })
}

const CATEGORY_SELECT: &str = "select id, slug, name, parent_id, default_risk, created_at, updated_at \
     from registry_categories";

#[async_trait::async_trait]
impl CategoryStore for PgRegistry {
    async fn categories(&self) -> Result<Vec<Category>, io::Error> {
        sqlx::query(AssertSqlSafe(format!("{CATEGORY_SELECT} order by slug")))
            .fetch_rows(&self.pool, category_of)
            .await
    }

    async fn category(&self, id: CategoryId) -> Result<Option<Category>, io::Error> {
        sqlx::query(AssertSqlSafe(format!("{CATEGORY_SELECT} where id = $1")))
            .bind(id.uuid())
            .fetch_row(&self.pool, category_of)
            .await
    }

    async fn insert_category(&self, category: &Category) -> Result<(), StoreError> {
        sqlx::query(
            "insert into registry_categories (id, slug, name, parent_id, default_risk, \
             created_at, updated_at) values ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(category.id.uuid())
        .bind(category.slug.as_str())
        .bind(category.name.as_str())
        .bind(category.parent.map(|id| id.uuid()))
        .bind(category.default_risk.as_str())
        .bind(category.created_at)
        .bind(category.updated_at)
        .run_unique(&self.pool, "a category with this slug exists")
        .await?;
        Ok(())
    }

    async fn update_category(&self, category: &Category) -> Result<(), StoreError> {
        sqlx::query(
            "update registry_categories set name = $2, parent_id = $3, default_risk = $4, \
             updated_at = $5 where id = $1",
        )
        .bind(category.id.uuid())
        .bind(category.name.as_str())
        .bind(category.parent.map(|id| id.uuid()))
        .bind(category.default_risk.as_str())
        .bind(category.updated_at)
        .run(&self.pool)
        .await?;
        Ok(())
    }

    async fn delete_category(&self, id: CategoryId) -> Result<bool, StoreError> {
        let done = sqlx::query("delete from registry_categories where id = $1")
            .bind(id.uuid())
            .execute(&self.pool)
            .await
            .map_err(|error| match &error {
                sqlx::Error::Database(database) if database.is_foreign_key_violation() => {
                    StoreError::Conflict(
                        "entities or child categories still use this category".to_owned(),
                    )
                }
                _ => StoreError::Io(failed(error)),
            })?;
        Ok(done.rows_affected() > 0)
    }
}
