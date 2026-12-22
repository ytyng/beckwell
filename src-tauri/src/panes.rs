//! Split pane settings (`panes` in config.yaml). Each time the window's tab area goes past a value,
//! one more column / row is added. Validated on load, so the same rules apply when the Settings
//! screen validates a save (`validate_config_doc`). The rules match `parseBreakpoints` in the
//! frontend's `settings-form.ts`.

use serde::{Deserialize, Serialize};

/// How many values each direction takes (up to 4 columns / 4 rows)
pub const MAX_BREAKPOINTS: usize = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "RawPanes")]
pub struct PanesConfig {
    pub column_breakpoints: Vec<u32>,
    pub row_breakpoints: Vec<u32>,
}

impl Default for PanesConfig {
    fn default() -> Self {
        Self {
            column_breakpoints: vec![1100],
            row_breakpoints: Vec::new(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawPanes {
    column_breakpoints: Option<Vec<u32>>,
    row_breakpoints: Option<Vec<u32>>,
}

impl TryFrom<RawPanes> for PanesConfig {
    type Error = String;

    fn try_from(raw: RawPanes) -> Result<Self, Self::Error> {
        let defaults = PanesConfig::default();
        let column_breakpoints = raw.column_breakpoints.unwrap_or(defaults.column_breakpoints);
        let row_breakpoints = raw.row_breakpoints.unwrap_or(defaults.row_breakpoints);
        check("panes.columnBreakpoints", &column_breakpoints)?;
        check("panes.rowBreakpoints", &row_breakpoints)?;
        Ok(Self {
            column_breakpoints,
            row_breakpoints,
        })
    }
}

fn check(key: &str, values: &[u32]) -> Result<(), String> {
    if values.len() > MAX_BREAKPOINTS {
        return Err(format!("{key}: up to {MAX_BREAKPOINTS} values"));
    }
    if values.contains(&0) {
        return Err(format!("{key}: use numbers greater than 0"));
    }
    if values.windows(2).any(|pair| pair[1] <= pair[0]) {
        return Err(format!("{key}: list the values in ascending order"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(yaml: &str) -> Result<PanesConfig, String> {
        serde_yaml::from_str::<PanesConfig>(yaml).map_err(|e| e.to_string())
    }

    #[test]
    fn missing_keys_take_the_defaults_and_an_empty_list_never_splits() {
        assert_eq!(parse("{}").unwrap(), PanesConfig::default());
        let config = parse("columnBreakpoints: []\nrowBreakpoints: [800]").unwrap();
        assert!(config.column_breakpoints.is_empty());
        assert_eq!(config.row_breakpoints, vec![800]);
    }

    #[test]
    fn rejects_too_many_zero_unordered_and_unknown_values() {
        assert!(parse("columnBreakpoints: [1, 2, 3, 4]").unwrap_err().contains("up to 3"));
        assert!(parse("rowBreakpoints: [0]").unwrap_err().contains("greater than 0"));
        assert!(parse("columnBreakpoints: [1200, 1100]").unwrap_err().contains("ascending"));
        assert!(parse("columnBreakpoints: [1100, 1100]").unwrap_err().contains("ascending"));
        assert!(parse("columnBreakpoints: [-1]").is_err());
        assert!(parse("columns: [1]").is_err());
    }
}
