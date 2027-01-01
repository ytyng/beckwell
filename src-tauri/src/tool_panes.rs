//! From which window width the tool panes of a tab open by themselves (`toolPanes` in config.yaml, in
//! points). 0: never. The same defaults as `DEFAULT_TOOL_PANE_WIDTHS` in the frontend's `tool-panes.ts`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ToolPanesConfig {
    pub terminal_min_width: u32,
    /// In a narrower window, a file opens in a window of its own
    pub preview_min_width: u32,
    pub files_min_width: u32,
    /// Sub-agents and background processes, while there are any
    pub lists_min_width: u32,
}

impl Default for ToolPanesConfig {
    fn default() -> Self {
        Self { terminal_min_width: 1000, preview_min_width: 1200, files_min_width: 1400, lists_min_width: 1400 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_keys_take_the_defaults_and_bad_values_are_refused() {
        let parse = |yaml: &str| serde_yaml::from_str::<ToolPanesConfig>(yaml);
        assert_eq!(parse("{}").unwrap(), ToolPanesConfig::default());
        let config = parse("terminalMinWidth: 0").unwrap();
        assert_eq!((config.terminal_min_width, config.preview_min_width), (0, 1200));
        assert!(parse("terminalMinWidth: -1").is_err());
        assert!(parse("terminal: 1").is_err());
    }
}
