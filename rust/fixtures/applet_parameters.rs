use anyhow::Context;
use std::collections::HashMap;

macro_rules! mc2_parameters {
    ($($game:literal),+ $(,)?) => {
        [$(include_str!(concat!("../../res/param/mc2/", stringify!($game), ".toml"))),+]
    };
}

const MC2_PARAMETERS: [&str; 15] =
    mc2_parameters![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

pub const MC2_GAME_COUNT: usize = MC2_PARAMETERS.len();

pub fn load_mc2(game: usize) -> anyhow::Result<HashMap<String, String>> {
    let source = game
        .checked_sub(1)
        .and_then(|index| MC2_PARAMETERS.get(index))
        .with_context(|| format!("expected an MC2 game number from 1 to {MC2_GAME_COUNT}"))?;
    toml::from_str(source).with_context(|| format!("invalid MC2 parameters in {game}.toml"))
}
