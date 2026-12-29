//! Replay the saved games and label quiet positions with a larger search.
use super::{game_start, legal};
use alex::{
    eval::STAGE5,
    nnue::features,
    position::Position,
    search::{quiet_for_training, search_nodes},
    types::{Side, VALUE_WIN},
};
use rand::{Rng, SeedableRng};
use rand_xoshiro::Xoshiro256StarStar;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs::File,
    io::{BufRead, BufReader},
    sync::Mutex,
    thread,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

// Limit long-game bias and retain short-lived crown configurations.
// Use a separate RNG stream from play and replay without cloning positions.
fn selection(game: &Value, opening: usize) -> Result<HashSet<usize>> {
    let mut rng = Xoshiro256StarStar::seed_from_u64(
        game["seed"].as_u64().ok_or("missing seed")? ^ 0x6a09_e667,
    );
    let mut p: Position = game_start(game)?.parse()?;
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for (ply, m) in game["moves"]
        .as_array()
        .ok_or("missing moves")?
        .iter()
        .enumerate()
    {
        let mv = p.read_move(m.as_str().ok_or("invalid move")?.to_owned())?;
        if !legal(&p).slice(0).iter().any(|m| m.mv == mv) {
            return Err(format!("Illegal move {m} at {p}").into());
        }
        if ply >= opening && seen.insert(p.zobrist_key()) && quiet_for_training(&mut p, &STAGE5) {
            let advanced =
                p.crown_sq(Side::Black) as usize >= 16 || (p.crown_sq(Side::White) as usize) < 48;
            candidates.push((advanced, rng.gen::<u64>(), ply));
        }
        p.do_move(mv, None);
    }
    candidates.sort_unstable_by_key(|&(advanced, key, _)| (!advanced, key));
    let keep = candidates.iter().take_while(|c| c.0).count().min(32);
    candidates[keep..].sort_unstable_by_key(|c| c.1);
    Ok(candidates.into_iter().take(128).map(|c| c.2).collect())
}

fn label(game: Value, nodes: u64, mixed: bool) -> Result<Value> {
    let startpos = game_start(&game)?;
    let mut p: Position = startpos.parse()?;
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    let mut incomplete = 0;
    let mut mates = 0;
    let opening = game["opening"].as_u64().ok_or("missing opening")? as usize;
    let selected = if game.get("profile").is_some() {
        Some(selection(&game, opening)?)
    } else {
        None
    };
    let teacher = &*STAGE5;
    if mixed
        && (selected.is_none()
            || game["teacher"] != "stage5"
            || !matches!(game["nodes"].as_u64(), Some(n) if n > 0 && n < nodes)
            || game["searches"].as_array().map(Vec::len) != game["moves"].as_array().map(Vec::len))
    {
        return Err("Expected diverse games with recorded searches below the retry budget".into());
    }
    let mut retries = 0;
    let mut deep_rows = Vec::new();
    for (ply, m) in game["moves"]
        .as_array()
        .ok_or("missing moves")?
        .iter()
        .enumerate()
    {
        let mv = p.read_move(m.as_str().ok_or("invalid move")?.to_owned())?;
        if selected.is_none() && !legal(&p).slice(0).iter().any(|m| m.mv == mv) {
            return Err(format!("Illegal move {m} at {p}").into());
        }
        let retain = match &selected {
            Some(plies) => plies.contains(&ply),
            None => {
                ply >= opening
                    && seen.insert(p.zobrist_key())
                    && quiet_for_training(&mut p, teacher)
            }
        };
        if retain {
            // Mixed labels keep completed single-PV scores from depth two onward.
            let cached = if selected.is_some()
                && game["teacher"] == "stage5"
                && (mixed || game["nodes"] == nodes)
            {
                serde_json::from_value::<Option<(i16, usize)>>(game["searches"][ply].clone())?
                    .filter(|&(_, depth)| !mixed || depth >= 2)
            } else {
                None
            };
            match cached.or_else(|| {
                retries += 1;
                search_nodes(&mut p, nodes, teacher).map(|info| (info.value, info.depth))
            }) {
                None => incomplete += 1,
                Some((value, _)) if value.abs() >= VALUE_WIN => mates += 1,
                Some((value, depth)) => {
                    if mixed && cached.is_none() {
                        deep_rows.push(rows.len());
                    }
                    let mut us = Vec::new();
                    let mut them = Vec::new();
                    features(&p, |a, b| {
                        us.push(a);
                        them.push(b)
                    });
                    rows.push(json!([
                        p.side == Side::Black,
                        value,
                        depth,
                        teacher.evaluate(&p),
                        us,
                        them
                    ]));
                }
            }
        }
        p.do_move(mv, None);
    }
    let mut record = json!({"startpos":startpos,"seed":game["seed"],"score":game["black_score"],"reason":game["reason"],"nodes":nodes,"incomplete":incomplete,"mates":mates,"rows":rows});
    record["teacher"] = json!("stage5");
    if mixed {
        record["nodes"] = game["nodes"].clone();
        record["retry_nodes"] = json!(nodes);
        record["retries"] = json!(retries);
        record["deep_rows"] = json!(deep_rows);
    }
    if selected.is_some() {
        record["profile"] = game["profile"].clone();
    }
    Ok(record)
}

pub fn generate(path: &str, nodes: u64, workers: usize, mixed: bool) -> Result<()> {
    if workers == 0 || nodes == 0 {
        return Err("Expected positive node and worker counts".into());
    }
    let input = Mutex::new(BufReader::new(File::open(path)?).lines());
    thread::scope(|s| {
        let mut handles = Vec::new();
        for _ in 0..workers {
            handles.push(thread::Builder::new().stack_size(16 << 20).spawn_scoped(
                s,
                || -> Result<()> {
                    loop {
                        let line = input.lock().unwrap().next();
                        let Some(line) = line else { return Ok(()) };
                        println!("{}", label(serde_json::from_str(&line?)?, nodes, mixed)?);
                    }
                },
            )?);
        }
        for h in handles {
            h.join().unwrap()?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{play, profile, Policy};

    #[test]
    fn standard_games_use_stage5_without_profile_sampling() {
        let game = play(1000011, 200, &STAGE5, &STAGE5, Policy::Standard);
        assert_eq!(game["teacher"], "stage5");
        assert_eq!(game["opening"], 4);
        assert!(game.get("profile").is_none());
        let rows = label(game, 200, false).unwrap();
        assert_eq!(rows["teacher"], "stage5");
        assert!(rows.get("profile").is_none());
    }

    #[test]
    fn diverse_games_balance_profiles_and_replay_with_the_recorded_teacher() {
        let mut counts = [[0; 2]; 5];
        for seed in 1000000..1000025 {
            counts[profile(seed) as usize][(seed % 5 == 0) as usize] += 1;
        }
        assert_eq!(counts, [[4, 1]; 5]);
        let game = play(1000011, 200, &STAGE5, &STAGE5, Policy::Diverse);
        assert_eq!(game["profile"], 2);
        assert_eq!(game["opening"], 20);
        let mut original = game.clone();
        original.as_object_mut().unwrap().remove("searches");
        assert_eq!(
            label(game.clone(), 200, false).unwrap(),
            label(original.clone(), 200, false).unwrap()
        );
        let rows = label(game.clone(), 400, false).unwrap();
        assert_eq!(rows["teacher"], "stage5");
        assert!(rows["rows"].as_array().unwrap().len() <= 128);
        assert_eq!(rows, label(original.clone(), 400, false).unwrap());
        assert!(label(original, 400, true).is_err());
        let mixed = label(game, 400, true).unwrap();
        assert_eq!(mixed["nodes"], 200);
        assert_eq!(mixed["retry_nodes"], 400);
        let deep = mixed["deep_rows"].as_array().unwrap();
        assert!(!deep.is_empty());
        for (i, row) in mixed["rows"].as_array().unwrap().iter().enumerate() {
            if deep.contains(&json!(i)) {
                assert!(rows["rows"].as_array().unwrap().contains(row));
            } else {
                assert!(row[2].as_u64().unwrap() >= 2);
            }
        }
    }
}
