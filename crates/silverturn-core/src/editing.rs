use serde::{Deserialize, Serialize};

/// Scaffolding for future post-conversion editing controls.
///
/// These parameters are intentionally inert for now. `silverturn-core` owns
/// the editing schema so later editing stages can be added, reordered, or
/// removed without forcing unrelated crates to define the model first.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct EditingConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure: Option<ExposureAdjust>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub white_balance: Option<WhiteBalanceAdjust>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<ContrastAdjust>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_shadow: Option<HighlightShadowAdjust>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_cast: Option<ColorCastAdjust>,
}

impl EditingConfig {
    pub fn is_empty(&self) -> bool {
        self.exposure.is_none()
            && self.white_balance.is_none()
            && self.contrast.is_none()
            && self.highlight_shadow.is_none()
            && self.color_cast.is_none()
    }
}

impl From<&crate::render::EditRecipe> for EditingConfig {
    fn from(recipe: &crate::render::EditRecipe) -> Self {
        Self {
            exposure: option_if_nonzero(recipe.exposure_ev).map(|ev| ExposureAdjust { ev }),
            white_balance: if recipe.temp != 0.0 || recipe.tint != 0.0 {
                Some(WhiteBalanceAdjust {
                    temp: recipe.temp,
                    tint: recipe.tint,
                })
            } else {
                None
            },
            contrast: option_if_nonzero(recipe.contrast).map(|amount| ContrastAdjust { amount }),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct ExposureAdjust {
    pub ev: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct WhiteBalanceAdjust {
    pub temp: f32,
    pub tint: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct ContrastAdjust {
    pub amount: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct HighlightShadowAdjust {
    pub highlights: f32,
    pub shadows: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct ColorCastAdjust {
    pub cyan_red: f32,
    pub magenta_green: f32,
    pub yellow_blue: f32,
}

fn option_if_nonzero(value: f32) -> Option<f32> {
    if value == 0.0 {
        None
    } else {
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::ConversionConfig;

    #[test]
    fn default_editing_config_is_empty() {
        assert!(EditingConfig::default().is_empty());
    }

    #[test]
    fn conversion_config_default_keeps_editing_inert() {
        let config = ConversionConfig::default();

        assert!(config.editing.is_empty());
    }

    #[test]
    fn editing_config_is_not_empty_when_any_single_adjust_unit_is_set() {
        let cases = [
            EditingConfig {
                exposure: Some(ExposureAdjust { ev: 0.25 }),
                ..EditingConfig::default()
            },
            EditingConfig {
                white_balance: Some(WhiteBalanceAdjust {
                    temp: 10.0,
                    tint: -2.0,
                }),
                ..EditingConfig::default()
            },
            EditingConfig {
                contrast: Some(ContrastAdjust { amount: 0.1 }),
                ..EditingConfig::default()
            },
            EditingConfig {
                highlight_shadow: Some(HighlightShadowAdjust {
                    highlights: -0.2,
                    shadows: 0.3,
                }),
                ..EditingConfig::default()
            },
            EditingConfig {
                color_cast: Some(ColorCastAdjust {
                    cyan_red: 0.1,
                    magenta_green: -0.1,
                    yellow_blue: 0.05,
                }),
                ..EditingConfig::default()
            },
        ];

        for config in cases {
            assert!(!config.is_empty());
        }
    }

    #[test]
    fn edit_recipe_conversion_only_maps_active_controls() {
        let recipe = crate::render::EditRecipe {
            exposure_ev: 0.5,
            temp: 4.0,
            tint: -2.0,
            contrast: 0.1,
            ..crate::render::EditRecipe::default()
        };

        let editing = EditingConfig::from(&recipe);

        assert_eq!(editing.exposure, Some(ExposureAdjust { ev: 0.5 }));
        assert_eq!(
            editing.white_balance,
            Some(WhiteBalanceAdjust {
                temp: 4.0,
                tint: -2.0
            })
        );
        assert_eq!(editing.contrast, Some(ContrastAdjust { amount: 0.1 }));
        assert!(editing.highlight_shadow.is_none());
        assert!(editing.color_cast.is_none());
    }
}
