//! How much work "Auto" may do. A model that the user chose is never touched.

use serde::{Deserialize, Serialize};

use crate::content::Shares;
use crate::family::AUTO_ID;
use crate::models;

/// The model that "Auto" takes for every picture with the least effort.
const LOW_MODEL: &str = "upscayl-lite-4x";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    #[default]
    Medium,
}

impl Effort {
    /// The levels that are offered, the least work first.
    pub const ALL: [Effort; 2] = [Effort::Low, Effort::Medium];

    pub fn parse(id: &str) -> Option<Effort> {
        Effort::ALL.into_iter().find(|effort| effort.id() == id)
    }

    pub fn id(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
        }
    }
}

/// The model that upscales a picture with this content. Only "Auto" is
/// resolved; every other id is returned unchanged.
pub fn picture_model(effort: Effort, id: &str, shares: &Shares) -> String {
    match effort {
        Effort::Low if id == AUTO_ID => LOW_MODEL.to_string(),
        _ => models::resolve_picture_model(id, shares),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offered_levels_parse_and_others_do_not() {
        assert_eq!(Effort::parse("low"), Some(Effort::Low));
        assert_eq!(Effort::parse("medium"), Some(Effort::Medium));
        assert_eq!(Effort::default(), Effort::Medium);
        for id in ["high", "max", "Low", ""] {
            assert_eq!(Effort::parse(id), None, "{id}");
        }
        for effort in Effort::ALL {
            assert_eq!(serde_json::json!(effort), effort.id());
        }
    }

    #[test]
    fn low_takes_the_light_model_and_medium_chooses_as_before() {
        let shares = |real, anime, text| Shares { real, anime, text };
        for s in [
            shares(1.0, 0.0, 0.0),
            shares(0.0, 1.0, 0.0),
            shares(0.0, 0.0, 1.0),
        ] {
            assert_eq!(picture_model(Effort::Low, AUTO_ID, &s), "upscayl-lite-4x");
            assert_eq!(
                picture_model(Effort::Medium, AUTO_ID, &s),
                models::resolve_picture_model(AUTO_ID, &s)
            );
            for effort in Effort::ALL {
                assert_eq!(picture_model(effort, "remacri-4x", &s), "remacri-4x");
            }
        }
    }
}
