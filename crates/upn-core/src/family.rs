//! "Orca SR": one general model and members of the same shape that were
//! fine-tuned from it. The automatic mixture mixes their weights before they are
//! loaded, so it is as fast as one model.

use std::path::{Path, PathBuf};

use upn_engine::ncnn::{self, Layer, LayerKind};

use crate::content::Shares;
use crate::paths::Paths;
use crate::{Error, Result};

/// The model id of the automatic mixture.
pub const AUTO_ID: &str = "orca-sr-auto-x2";
/// The general model, also what "Auto" is without members.
pub const CORE_ID: &str = "orca-sr-core-x2";
/// Names the files of the family, next to them.
const FILE: &str = "orca-sr-x2.family.json";
/// The mixture moves in steps of this many parts of the whole.
const STEPS: u8 = 4;

/// The files of the family that are there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Members {
    pub dir: PathBuf,
    pub core: String,
    /// Only members with a graph equal to that of the core.
    pub real: Option<String>,
    pub anime: Option<String>,
}

/// Which members there are. Without the family file or a member, that member
/// counts as the core.
pub fn available(paths: &Paths) -> Members {
    let dirs = paths.model_dirs();
    let named = dirs.iter().find_map(|dir| {
        let text = std::fs::read(dir.join(FILE)).ok()?;
        let value: serde_json::Value = serde_json::from_slice(&text).ok()?;
        Some((dir.clone(), value))
    });
    let (dir, value) = named.unwrap_or_else(|| {
        let has_core = |dir: &&PathBuf| dir.join(format!("{CORE_ID}.param")).is_file();
        let dir = dirs.iter().find(has_core).or_else(|| dirs.first());
        (dir.cloned().unwrap_or_default(), serde_json::Value::Null)
    });
    // A name becomes a file name.
    let name = |key: &str| {
        value[key]
            .as_str()
            .filter(|n| !n.is_empty() && !n.contains(['/', '\\', ':']))
            .map(str::to_string)
    };
    let core = name("core").unwrap_or_else(|| CORE_ID.to_string());
    let base = ncnn::load(&dir, &core).ok();
    let member = |key: &str| {
        let name = name(key)?;
        let layers = ncnn::load(&dir, &name).ok()?;
        base.as_ref()
            .is_some_and(|base| same_graph(base, &layers))
            .then_some(name)
    };
    let (real, anime) = (member("real"), member("anime"));
    Members {
        dir,
        core,
        real,
        anime,
    }
}

/// How much of each member a scene gets, in quarters. The rest is the core.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Mix {
    pub real: u8,
    pub anime: u8,
}

impl Mix {
    /// The mixture nearest to the shares. Text and missing members count as
    /// the core.
    pub fn from_shares(shares: &Shares, members: &Members) -> Mix {
        let part = |share: f32, there: bool| {
            if there {
                share.clamp(0.0, 1.0) * f32::from(STEPS)
            } else {
                0.0
            }
        };
        let real = part(shares.real, members.real.is_some());
        let anime = part(shares.anime, members.anime.is_some());
        let mut mix = Mix {
            real: real.round() as u8,
            anime: anime.round() as u8,
        };
        // Both rounded up can be one step too many: take it from the one that
        // was rounded up more.
        while mix.real + mix.anime > STEPS {
            if f32::from(mix.real) - real >= f32::from(mix.anime) - anime {
                mix.real -= 1;
            } else {
                mix.anime -= 1;
            }
        }
        mix
    }

    /// (real, anime, core), adding up to 1.
    pub fn parts(self) -> (f32, f32, f32) {
        let part = |n: u8| f32::from(n) / f32::from(STEPS);
        (
            part(self.real),
            part(self.anime),
            part(STEPS.saturating_sub(self.real + self.anime)),
        )
    }
}

/// The same layers in the same order with weights of the same size, so that only
/// numbers that are stored in the weights differ.
pub fn same_graph(a: &[Layer], b: &[Layer]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.inputs == b.inputs
                && a.outputs == b.outputs
                && match (&a.kind, &b.kind) {
                    (LayerKind::Convolution(a), LayerKind::Convolution(b)) => {
                        (a.inputs, a.outputs, a.weights.len(), a.bias.len())
                            == (b.inputs, b.outputs, b.weights.len(), b.bias.len())
                            && a.leaky == b.leaky
                    }
                    (LayerKind::PReLU(a), LayerKind::PReLU(b)) => a.len() == b.len(),
                    (a, b) => a == b,
                }
        })
}

/// `value` of the core moved towards the members.
fn blend(value: &mut [f32], other: &[f32], core: &[f32], part: f32) {
    for ((value, &other), &core) in value.iter_mut().zip(other).zip(core) {
        *value += part * (other - core);
    }
}

/// The layers of the mixture. `real` and `anime` are needed where the mixture
/// has a part of them, and must have the graph of `core`.
pub fn mix(
    core: &[Layer],
    real: Option<&[Layer]>,
    anime: Option<&[Layer]>,
    mix: Mix,
) -> Result<Vec<Layer>> {
    let (real_part, anime_part, _) = mix.parts();
    let mut layers = core.to_vec();
    for (member, part) in [(real, real_part), (anime, anime_part)] {
        if part == 0.0 {
            continue;
        }
        let member = member
            .filter(|member| same_graph(core, member))
            .ok_or_else(|| Error::failed("A member of the model family does not fit."))?;
        for ((layer, other), base) in layers.iter_mut().zip(member).zip(core) {
            match (&mut layer.kind, &other.kind, &base.kind) {
                (
                    LayerKind::Convolution(to),
                    LayerKind::Convolution(other),
                    LayerKind::Convolution(base),
                ) => {
                    blend(&mut to.weights, &other.weights, &base.weights, part);
                    blend(&mut to.bias, &other.bias, &base.bias, part);
                }
                (LayerKind::PReLU(to), LayerKind::PReLU(other), LayerKind::PReLU(base)) => {
                    blend(to, other, base, part);
                }
                _ => {}
            }
        }
    }
    Ok(layers)
}

/// The files of the members, for the hash of a session.
pub fn files(members: &Members) -> Vec<PathBuf> {
    let file = |name: &String, ext: &str| Path::new(&members.dir).join(format!("{name}.{ext}"));
    [&members.real, &members.anime]
        .into_iter()
        .flatten()
        .flat_map(|name| [file(name, "param"), file(name, "bin")])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shares(real: f32, anime: f32) -> Shares {
        Shares {
            real,
            anime,
            text: 1.0 - real - anime,
        }
    }

    fn members(real: bool, anime: bool) -> Members {
        Members {
            dir: PathBuf::new(),
            core: CORE_ID.into(),
            real: real.then(|| "r".into()),
            anime: anime.then(|| "a".into()),
        }
    }

    #[test]
    fn mixtures_are_quarters_that_never_exceed_the_whole() {
        let all = members(true, true);
        let at = |real, anime| Mix::from_shares(&shares(real, anime), &all);
        assert_eq!(at(0.0, 0.0), Mix::default());
        assert_eq!(at(0.6, 0.1), Mix { real: 2, anime: 0 });
        assert_eq!(at(0.2, 0.7), Mix { real: 1, anime: 3 });
        // 2.5 and 1.5 quarters would round to five.
        let half = at(0.625, 0.375);
        assert_eq!(half.real + half.anime, 4);
        for r in 0..=20 {
            for a in 0..=20 - r {
                let mix = at(r as f32 / 20.0, a as f32 / 20.0);
                assert!(mix.real + mix.anime <= 4, "{r} {a} {mix:?}");
            }
        }
        let only_anime = Mix::from_shares(&shares(0.5, 0.5), &members(false, true));
        assert_eq!(only_anime, Mix { real: 0, anime: 2 });
        assert_eq!(only_anime.parts(), (0.0, 0.5, 0.5));
    }

    #[test]
    fn weights_are_mixed_and_other_graphs_refused() {
        let core = upn_engine::synthetic::compact(8, 1, 2);
        let mut other = core.clone();
        for layer in &mut other {
            match &mut layer.kind {
                LayerKind::Convolution(c) => c.weights.iter_mut().for_each(|w| *w += 4.0),
                LayerKind::PReLU(slopes) => slopes.iter_mut().for_each(|s| *s += 4.0),
                _ => {}
            }
        }
        let mixed = mix(&core, Some(&other), None, Mix { real: 1, anime: 0 }).unwrap();
        let first = |layers: &[Layer]| {
            layers
                .iter()
                .find_map(|l| match &l.kind {
                    LayerKind::Convolution(c) => Some(c.weights[0]),
                    _ => None,
                })
                .unwrap()
        };
        assert!((first(&mixed) - first(&core) - 1.0).abs() < 1e-5);
        assert!(same_graph(&core, &mixed));
        let wider = upn_engine::synthetic::compact(12, 1, 2);
        assert!(!same_graph(&core, &wider));
        assert!(mix(&core, Some(&wider), None, Mix { real: 1, anime: 0 }).is_err());
        // Without a part of it, a member is not needed.
        assert!(mix(&core, None, None, Mix::default()).is_ok());
    }
}
