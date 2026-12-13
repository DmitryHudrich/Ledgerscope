use std::{collections::HashMap, sync::Arc};

use time::OffsetDateTime;

use domain::registry::{CategoryId, CategoryName, CategorySlug, Risk, Scope};

use crate::{
    account::AccountError,
    registry::{
        gate::Gate,
        model::{Actor, Category},
        ports::CategoryStore,
    },
};

#[derive(Clone, Debug)]
pub struct NewCategory {
    pub slug: String,
    pub name: String,
    pub parent: Option<CategoryId>,
    pub default_risk: Risk,
}

#[derive(Clone, Debug, Default)]
pub struct CategoryPatch {
    pub slug: Option<String>,
    pub name: Option<String>,
    pub parent: Option<Option<CategoryId>>,
    pub default_risk: Option<Risk>,
}

pub struct CategoryService {
    store: Arc<dyn CategoryStore>,
    gate: Arc<Gate>,
}

impl CategoryService {
    pub fn new(store: Arc<dyn CategoryStore>, gate: Arc<Gate>) -> Self {
        Self { store, gate }
    }

    pub async fn list(&self) -> Result<Vec<Category>, AccountError> {
        Ok(self.store.categories().await?)
    }

    pub async fn create(&self, actor: &Actor, new: NewCategory) -> Result<Category, AccountError> {
        self.gate.viewer(actor).await?.writable(Scope::Global)?;
        let slug = CategorySlug::parse(&new.slug)?;
        let name = CategoryName::parse(&new.name)?;
        if let Some(parent) = new.parent {
            self.existing(parent).await?;
        }

        let now = OffsetDateTime::now_utc();
        let category = Category {
            id: CategoryId::new(),
            slug,
            name,
            parent: new.parent,
            default_risk: new.default_risk,
            created_at: now,
            updated_at: now,
        };
        self.store.insert_category(&category).await?;
        Ok(category)
    }

    pub async fn update(
        &self,
        actor: &Actor,
        id: CategoryId,
        patch: CategoryPatch,
    ) -> Result<Category, AccountError> {
        self.gate.viewer(actor).await?.writable(Scope::Global)?;
        let mut category = self.existing(id).await?;

        if let Some(slug) = patch.slug
            && slug.trim() != category.slug.as_str()
        {
            return Err(AccountError::Unprocessable(
                "a category slug never changes, create another category instead".to_owned(),
            ));
        }
        if let Some(name) = patch.name {
            category.name = CategoryName::parse(&name)?;
        }
        if let Some(risk) = patch.default_risk {
            category.default_risk = risk;
        }
        if let Some(parent) = patch.parent {
            if let Some(parent) = parent {
                let all = self.store.categories().await?;
                if forms_cycle(&all, id, parent) {
                    return Err(AccountError::invalid(
                        "a category cannot sit under itself or its own children",
                    ));
                }
                if !all.iter().any(|category| category.id == parent) {
                    return Err(AccountError::NotFound("parent category"));
                }
            }
            category.parent = parent;
        }
        category.updated_at = OffsetDateTime::now_utc();
        self.store.update_category(&category).await?;
        Ok(category)
    }

    pub async fn delete(&self, actor: &Actor, id: CategoryId) -> Result<(), AccountError> {
        self.gate.viewer(actor).await?.writable(Scope::Global)?;
        if self.store.delete_category(id).await? {
            Ok(())
        } else {
            Err(AccountError::NotFound("category"))
        }
    }

    async fn existing(&self, id: CategoryId) -> Result<Category, AccountError> {
        self.store
            .category(id)
            .await?
            .ok_or(AccountError::NotFound("category"))
    }
}

fn forms_cycle(all: &[Category], id: CategoryId, parent: CategoryId) -> bool {
    let parents: HashMap<CategoryId, Option<CategoryId>> = all
        .iter()
        .map(|category| (category.id, category.parent))
        .collect();
    let mut cursor = Some(parent);
    let mut steps = 0;
    while let Some(current) = cursor {
        if current == id || steps > all.len() {
            return true;
        }
        cursor = parents.get(&current).copied().flatten();
        steps += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn category(parent: Option<CategoryId>) -> Category {
        let now = OffsetDateTime::now_utc();
        Category {
            id: CategoryId::new(),
            slug: CategorySlug::parse("x").unwrap(),
            name: CategoryName::parse("X").unwrap(),
            parent,
            default_risk: Risk::Low,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn a_category_cannot_sit_under_its_own_child() {
        let illicit = category(None);
        let scam = category(Some(illicit.id));
        let all = vec![illicit.clone(), scam.clone()];

        assert!(forms_cycle(&all, illicit.id, scam.id));
        assert!(forms_cycle(&all, illicit.id, illicit.id));
        assert!(!forms_cycle(&all, scam.id, illicit.id));
    }
}
