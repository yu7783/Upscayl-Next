//! How much work "Auto" may do. A model that the user chose is never touched.
//!
//! The recipes come from measurements (docs/V3_EFFORT.md): mixing two models
//! helps drawings and text; photos only get softer, so they keep one model.

use serde::{Deserialize, Serialize};

use crate::content::Shares;
use crate::family::AUTO_ID;
use crate::models;

const LIGHT: &str = "upscayl-lite-4x";
const STANDARD: &str = "upscayl-standard-4x";
const DRAWING: &str = "digital-art-4x";

/// The model that is mixed into drawn scenes of a video.
pub const ANIME_VIDEO_ID: &str = "realesr-animevideov3-x2";
/// A scene counts as drawn from this share on. Flat drawings have 0.7 and
/// more, films less than 0.5.
pub const DRAWN_SCENE: f32 = 0.6;

/// Weights are parts of this whole, so that a mixture fits in 16 bits.
pub const WHOLE: u16 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    #[default]
    Medium,
    High,
    XHigh,
}

impl Effort {
    /// The levels that are offered, the least work first.
    pub const ALL: [Effort; 4] = [Effort::Low, Effort::Medium, Effort::High, Effort::XHigh];

    pub fn parse(id: &str) -> Option<Effort> {
        Effort::ALL.into_iter().find(|effort| effort.id() == id)
    }

    pub fn id(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::XHigh => "xhigh",
        }
    }

    /// The levels above medium look at each picture on its own and may run more
    /// than one model, so the id "Auto" stays in their jobs.
    pub fn mixes(self) -> bool {
        matches!(self, Effort::High | Effort::XHigh)
    }
}

/// One model of a mixture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub model: String,
    /// Of `WHOLE`.
    pub weight: u16,
    /// Average over the eight turned and mirrored inputs.
    pub tta: bool,
}

/// What upscales one picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    /// Never empty; the weights add up to `WHOLE`.
    pub parts: Vec<Part>,
    /// Bring colour and brightness of the result back to those of the input.
    pub restore: bool,
}

impl Recipe {
    /// One model as it is, what every job without a mixture does.
    pub fn single(model: &str) -> Recipe {
        Recipe {
            parts: vec![Part {
                model: model.to_string(),
                weight: WHOLE,
                tta: false,
            }],
            restore: false,
        }
    }

    fn mean(models: &[&str], tta: bool) -> Recipe {
        let count = models.len() as u16;
        let parts = models.iter().enumerate().map(|(n, model)| Part {
            model: model.to_string(),
            // The first takes what the division leaves.
            weight: WHOLE / count + if n == 0 { WHOLE % count } else { 0 },
            tta,
        });
        Recipe {
            parts: parts.collect(),
            restore: true,
        }
    }
}

/// How to upscale a picture with this content. Only "Auto" is resolved; every
/// other id gives that model alone.
pub fn picture_recipe(effort: Effort, id: &str, shares: &Shares) -> Recipe {
    if id != AUTO_ID {
        return Recipe::single(id);
    }
    // The first model is the one that medium takes.
    let first = models::resolve_picture_model(id, shares);
    match effort {
        Effort::Low => Recipe::single(LIGHT),
        Effort::Medium => Recipe::single(&first),
        Effort::High if first == STANDARD => Recipe::mean(&[STANDARD], false),
        Effort::High => Recipe::mean(&[&first, STANDARD], false),
        Effort::XHigh if first == STANDARD => Recipe::mean(&[STANDARD], false),
        Effort::XHigh => Recipe::mean(&[&first, STANDARD, other(&first)], false),
    }
}

/// The third model next to `first` and the standard one.
fn other(first: &str) -> &'static str {
    if first == LIGHT {
        DRAWING
    } else {
        LIGHT
    }
}

/// The id for a picture job: the model itself where one model does it, else
/// still "Auto", to be resolved for each picture.
pub fn picture_model(effort: Effort, id: &str, shares: &Shares) -> String {
    if id == AUTO_ID && !effort.mixes() {
        return picture_recipe(effort, id, shares).parts[0].model.clone();
    }
    id.to_string()
}

/// How the model is called in the names of results. An existing result is
/// found by its name, so each level that mixes needs its own.
pub fn name_of(effort: Effort, id: &str) -> String {
    if id == AUTO_ID && effort.mixes() {
        format!("{AUTO_ID}-{}", effort.id())
    } else {
        id.to_string()
    }
}

/// What "Auto" does with the frames of a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoPlan {
    /// The weight of `ANIME_VIDEO_ID` in drawn scenes, of `WHOLE`; 0 = never.
    pub anime: u16,
    /// Average with the result of the mirrored frame.
    pub mirror: bool,
}

/// Low and medium are the general model alone, which is the fastest there is.
pub fn video_plan(effort: Effort, id: &str) -> VideoPlan {
    let (anime, mirror) = match effort {
        _ if id != AUTO_ID => (0, false),
        Effort::Low | Effort::Medium => (0, false),
        Effort::High => (WHOLE / 4, false),
        Effort::XHigh => (WHOLE / 4, true),
    };
    VideoPlan { anime, mirror }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [(Shares, &str); 3] = [
        (shares(1.0, 0.0, 0.0), STANDARD),
        (shares(0.0, 1.0, 0.0), DRAWING),
        (shares(0.0, 0.0, 1.0), LIGHT),
    ];

    const fn shares(real: f32, anime: f32, text: f32) -> Shares {
        Shares { real, anime, text }
    }

    #[test]
    fn offered_levels_parse_and_others_do_not() {
        for effort in Effort::ALL {
            assert_eq!(Effort::parse(effort.id()), Some(effort));
            assert_eq!(serde_json::json!(effort), effort.id());
        }
        assert_eq!(Effort::default(), Effort::Medium);
        for id in ["max", "Low", ""] {
            assert_eq!(Effort::parse(id), None, "{id}");
        }
    }

    #[test]
    fn low_and_medium_are_one_model_and_a_chosen_model_stays() {
        for (s, own) in &KINDS {
            assert_eq!(picture_model(Effort::Low, AUTO_ID, s), LIGHT);
            assert_eq!(picture_model(Effort::Medium, AUTO_ID, s), *own);
            for effort in Effort::ALL {
                assert_eq!(picture_model(effort, "remacri-4x", s), "remacri-4x");
                assert_eq!(
                    picture_recipe(effort, "remacri-4x", s),
                    Recipe::single("remacri-4x")
                );
                assert_eq!(name_of(effort, "remacri-4x"), "remacri-4x");
            }
        }
    }

    #[test]
    fn mixtures_are_whole_and_start_with_the_model_of_medium() {
        for effort in [Effort::High, Effort::XHigh] {
            for (s, own) in &KINDS {
                let recipe = picture_recipe(effort, AUTO_ID, s);
                let sum: u16 = recipe.parts.iter().map(|part| part.weight).sum();
                assert_eq!(sum, WHOLE);
                assert_eq!(recipe.parts[0].model, *own);
                assert!(recipe.restore);
                let mut models: Vec<_> = recipe.parts.iter().map(|p| &p.model).collect();
                models.sort();
                models.dedup();
                assert_eq!(models.len(), recipe.parts.len());
                assert_eq!(picture_model(effort, AUTO_ID, s), AUTO_ID);
            }
        }
        // Results of different levels must not be taken for each other.
        assert_eq!(name_of(Effort::High, AUTO_ID), "orca-sr-auto-x2-high");
        assert_eq!(name_of(Effort::XHigh, AUTO_ID), "orca-sr-auto-x2-xhigh");
    }

    #[test]
    fn only_auto_mixes_in_videos() {
        assert_eq!(video_plan(Effort::High, "orca-sr-core-x2").anime, 0);
        assert_eq!(video_plan(Effort::Medium, AUTO_ID).anime, 0);
        assert!(video_plan(Effort::High, AUTO_ID).anime > 0);
        assert!(video_plan(Effort::XHigh, AUTO_ID).mirror);
    }
}
