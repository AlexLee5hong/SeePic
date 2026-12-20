use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// 应用配置：快速复制/移动的目标目录 + 偏好设置
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    /// 快速复制/移动面板的 9 个目标目录
    pub destinations: Vec<String>,
    /// 幻灯片间隔（秒）
    pub slideshow_secs: f32,
    /// 缩略图面板高度（像素）
    pub panel_height: f32,
    /// 是否显示缩略图面板
    pub show_panel: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            destinations: vec![
                "C:\\WorkBuddy工作目录".into(),
                "~".into(),
                "~\\Desktop".into(),
                "~\\Downloads".into(),
                "~\\Pictures".into(),
                "~\\Documents".into(),
                "".into(),
                "".into(),
                "".into(),
            ],
            slideshow_secs: 3.0,
            panel_height: 120.0,
            show_panel: false,
        }
    }
}

fn config_path() -> PathBuf {
    directories::ProjectDirs::from("", "", "SeePic")
        .map(|p| p.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
        .join("config.json")
}

impl Config {
    pub fn load() -> Self {
        let path = config_path();
        fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .map(|mut config| {
                config.destinations.resize(9, String::new());
                config.slideshow_secs = config.slideshow_secs.clamp(0.5, 3600.0);
                config.panel_height = config.panel_height.clamp(64.0, 320.0);
                config
            })
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let path = config_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = fs::write(&path, s);
        }
    }

    /// 展开 `~` 为用户主目录
    pub fn resolve_dest(&self, i: usize) -> Option<PathBuf> {
        let s = self.destinations.get(i)?.trim();
        if s.is_empty() {
            return None;
        }
        let expanded = if let Some(rest) = s.strip_prefix("~/").or_else(|| s.strip_prefix("~\\")) {
            let home = dirs_home()?;
            home.join(rest)
        } else if s == "~" {
            dirs_home()?
        } else {
            PathBuf::from(s)
        };
        Some(expanded)
    }
}

fn dirs_home() -> Option<PathBuf> {
    directories::UserDirs::new().map(|u| u.home_dir().to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_config_keeps_preferences_and_defaults_new_fields() {
        let config: Config = serde_json::from_str(r#"{"show_panel":true}"#).unwrap();
        assert!(config.show_panel);
        assert_eq!(config.panel_height, Config::default().panel_height);
        assert_eq!(config.destinations.len(), 9);
    }

    #[test]
    fn home_paths_support_both_separators() {
        let config = Config {
            destinations: vec!["~/Pictures".into(), "~\\Pictures".into()],
            ..Config::default()
        };
        let expected = dirs_home().unwrap().join("Pictures");
        assert_eq!(config.resolve_dest(0), Some(expected.clone()));
        assert_eq!(config.resolve_dest(1), Some(expected));
    }
}

/// 判断一个字符串路径是否指向已存在的目录
pub fn dir_exists(p: &str) -> bool {
    Path::new(p).is_dir()
}
