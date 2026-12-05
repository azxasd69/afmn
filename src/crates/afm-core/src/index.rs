use serde_json::Value;

/// Запрос к локальному индексу. Пустые поля не ограничивают выборку.
#[derive(Debug, Clone)]
pub struct Query {
    pub text: Option<String>,
    pub kind: Option<String>,
    pub tags: Vec<String>,
    pub author: Option<String>,
    pub license: Option<String>,
    pub limit: usize,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            text: None,
            kind: None,
            tags: Vec::new(),
            author: None,
            license: None,
            limit: 50,
        }
    }
}

pub fn matches(manifest: &Value, query: &Query) -> bool {
    if let Some(kind) = &query.kind {
        let value = manifest.get("kind").and_then(Value::as_str).unwrap_or("");
        if !value.eq_ignore_ascii_case(kind) {
            return false;
        }
    }
    if let Some(author) = &query.author {
        let value = manifest.get("author").and_then(Value::as_str).unwrap_or("");
        if value != author {
            return false;
        }
    }
    if let Some(license) = &query.license {
        let value = manifest
            .get("license")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !value.eq_ignore_ascii_case(license) {
            return false;
        }
    }
    if !query.tags.is_empty() {
        let tags: Vec<String> = manifest
            .get("tags")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|tag| tag.to_ascii_lowercase())
                    .collect()
            })
            .unwrap_or_default();
        for tag in &query.tags {
            if !tags.contains(&tag.to_ascii_lowercase()) {
                return false;
            }
        }
    }
    if let Some(text) = &query.text {
        let needle = text.to_lowercase();
        let mut haystack = String::new();
        for field in ["name", "description", "kind", "license"] {
            if let Some(value) = manifest.get(field).and_then(Value::as_str) {
                haystack.push_str(&value.to_lowercase());
                haystack.push(' ');
            }
        }
        if let Some(items) = manifest.get("tags").and_then(Value::as_array) {
            for item in items.iter().filter_map(Value::as_str) {
                haystack.push_str(&item.to_lowercase());
                haystack.push(' ');
            }
        }
        if !haystack.contains(&needle) {
            return false;
        }
    }
    true
}

pub fn search(manifests: &[Value], query: &Query) -> Vec<Value> {
    manifests
        .iter()
        .filter(|manifest| matches(manifest, query))
        .take(query.limit.max(1))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Vec<Value> {
        vec![
            json!({"name": "pdf-extract", "kind": "skill", "tags": ["pdf", "ocr"], "author": "did:key:zA", "license": "MIT", "description": "Извлечение текста"}),
            json!({"name": "afm-spec", "kind": "document", "tags": ["spec"], "author": "did:key:zB", "license": "unknown", "description": "Спецификация"}),
        ]
    }

    #[test]
    fn filters_by_kind_and_tag() {
        let query = Query {
            kind: Some("skill".into()),
            tags: vec!["pdf".into()],
            ..Query::default()
        };
        let found = search(&sample(), &query);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0]["name"], "pdf-extract");
    }

    #[test]
    fn searches_text_case_insensitive() {
        let query = Query {
            text: Some("СПЕЦИФИКАЦИЯ".into()),
            ..Query::default()
        };
        let found = search(&sample(), &query);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0]["name"], "afm-spec");
    }

    #[test]
    fn respects_limit() {
        let query = Query {
            limit: 1,
            ..Query::default()
        };
        assert_eq!(search(&sample(), &query).len(), 1);
    }
}
