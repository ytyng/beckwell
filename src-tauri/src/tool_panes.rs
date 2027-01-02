//! The window widths the tool panes of a tab go by (`toolPanes` in config.yaml, in points). 0: never.
//! The same defaults as `DEFAULT_TOOL_PANE_WIDTHS` in the frontend's `tool-panes.ts`.

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ToolPanesConfig {
    /// When the window gets wider than this, the terminal opens in the tabs that show only the chat
    pub terminal_min_width: u32,
    /// In a narrower window, a file opens in a window of its own
    pub preview_min_width: u32,
    /// Had a meaning until 0.79.0. Still read, so that a config.yaml with them keeps working
    #[serde(rename = "filesMinWidth", skip_serializing)]
    _files_min_width: IgnoredAny,
    #[serde(rename = "listsMinWidth", skip_serializing)]
    _lists_min_width: IgnoredAny,
}

impl Default for ToolPanesConfig {
    fn default() -> Self {
        Self {
            terminal_min_width: 1200,
            preview_min_width: 1200,
            _files_min_width: IgnoredAny,
            _lists_min_width: IgnoredAny,
        }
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

    #[test]
    fn the_widths_of_older_versions_are_read_and_dropped() {
        let config: ToolPanesConfig = serde_yaml::from_str("filesMinWidth: 1400\nlistsMinWidth: 1500").unwrap();
        assert_eq!(config, ToolPanesConfig::default());
        assert_eq!(
            serde_json::to_value(&config).unwrap(),
            serde_json::json!({ "terminalMinWidth": 1200, "previewMinWidth": 1200 })
        );
    }
}
