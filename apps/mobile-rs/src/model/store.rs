use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{AppSettings, PartReceipt, QueueRow};

pub const STORE_SCHEMA_VERSION: u32 = 1;

/// The whole persisted document. Only `infra::store` reads and writes it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StoreState {
    pub schema_version: u32,
    pub settings: AppSettings,
    pub rows: BTreeMap<String, QueueRow>,
    pub parts: BTreeMap<String, PartReceipt>,
    pub meta: BTreeMap<String, String>,
}

impl Default for StoreState {
    fn default() -> Self {
        Self {
            schema_version: STORE_SCHEMA_VERSION,
            settings: AppSettings::default(),
            rows: BTreeMap::new(),
            parts: BTreeMap::new(),
            meta: BTreeMap::new(),
        }
    }
}

pub fn part_key(upload_id: &str, part_index: u32) -> String {
    format!("{upload_id}:{part_index}")
}
