mod dataset;
mod geometry;

use alex::{
    eval::{Evaluator, DEFAULT, STAGE5},
    movegen::{GenType, MoveList},
    nnue::Network,
    position::{Position, Repetition, INITIAL},
    search::{search_candidates, search_nodes},
    types::{
        get_from, get_move_type, get_to, is_demise, move_to_mfen, Move, MoveType, Side,
        Value as Score,
    },
};
use rand::{
    distributions::{Distribution, WeightedIndex},
    Rng, SeedableRng,
};
use rand_xoshiro::Xoshiro256StarStar;
use serde_json::{json, Value};
use std::{env, error::Error, fs, thread};

// Games written before the two-arrow correction had no startpos field.
const LEGACY_START: &str = "bngkpgnb/llhhhhll/8/8/8/8/LLHHHHLL/BNGPKGNB b - 0 0";
const OPENING: usize = 8;
const LIMIT: usize = 1000;

fn game_start(game: &Value) -> Result<&str, &'static str> {
    match game.get("startpos") {
        None => Ok(LEGACY_START),
        Some(value) => value.as_str().ok_or("invalid startpos"),
    }
}

fn extract(path: &str, model: &Evaluator) -> Result<(), Box<dyn Error>> {
    use alex::{
        eval::{training_features, DEFAULT_WEIGHTS},
        search::quiet_for_training,
    };
    use std::io::{BufRead, BufReader};
    println!("{}", json!({"default":DEFAULT_WEIGHTS}));
    for line in BufReader::new(fs::File::open(path)?).lines() {
        let game: Value = serde_json::from_str(&line?)?;
        let startpos = game_start(&game)?;
        let mut p: Position = startpos.parse()?;
        let mut seen = std::collections::HashSet::new();
        let mut rows = Vec::new();
        for (ply, notation) in game["moves"]
            .as_array()
            .ok_or("missing moves")?
            .iter()
            .enumerate()
        {
            let mv = p.read_move(notation.as_str().ok_or("invalid move")?.to_owned())?;
            if !legal(&p).slice(0).iter().any(|m| m.mv == mv) {
                return Err(format!("illegal move {notation} at {p}").into());
            }
            if ply >= game["opening"].as_u64().ok_or("missing opening")? as usize
                && seen.insert(p.zobrist_key())
                && quiet_for_training(&mut p, &DEFAULT)
            {
                let sign = if p.side == Side::Black { 1 } else { -1 };
                rows.push(json!([
                    sign * DEFAULT.evaluate(&p),
                    sign * model.evaluate(&p),
                    training_features(&p)
                ]));
            }
            p.do_move(mv, None);
        }
        println!(
            "{}",
            json!({"startpos":startpos,"seed":game["seed"],"score":game["black_score"],"rows":rows})
        );
    }
    Ok(())
}

fn legal(p: &Position) -> MoveList {
    let mut list = MoveList::new();
    list.generate(p, GenType::Legal);
    list
}

fn sample(candidates: &[(Move, Score)], rng: &mut Xoshiro256StarStar) -> Option<Move> {
    let best = candidates.first()?.1;
    let weights = candidates.iter().map(|&(_, v)| {
        let gap = i32::from(best) - i32::from(v);
        if gap <= 200 {
            (-f64::from(gap) / 100.).exp()
        } else {
            0.
        }
    });
    let i = WeightedIndex::new(weights).unwrap().sample(rng);
    Some(candidates[i].0)
}

#[derive(Clone, Copy, PartialEq)]
enum Policy {
    Arena,
    Standard,
    Diverse,
}

// Every seed group contains one validation game and four training games.
// Keep the profile independent of the split and of worker scheduling.
fn profile(seed: u64) -> u64 {
    (seed / 5) % 5
}

fn opening_move(p: &Position, list: &MoveList, rng: &mut Xoshiro256StarStar, group: u64) -> Move {
    let moves = list.slice(0);
    let weights = moves.iter().map(|m| {
        let mv = m.mv;
        let kind = get_move_type(mv);
        let crown = kind == MoveType::Normal && get_from(mv) == p.crown_sq(p.side);
        let advance = if crown {
            let from = get_from(mv) as usize / 8;
            let to = get_to(mv) as usize / 8;
            if p.side == Side::Black {
                to > from
            } else {
                to < from
            }
        } else {
            false
        };
        match group {
            2 if advance && !is_demise(mv) => 60,
            2 if crown && !is_demise(mv) => 15,
            3 if is_demise(mv) => 4,
            4 if matches!(kind, MoveType::Shoot | MoveType::Return | MoveType::Supply) => 10,
            _ if is_demise(mv) && group != 0 => 1,
            _ => 3,
        }
    });
    moves[WeightedIndex::new(weights).unwrap().sample(rng)].mv
}

fn play(seed: u64, nodes: u64, black: &Evaluator, white: &Evaluator, policy: Policy) -> Value {
    let diversify = policy != Policy::Arena;
    let diverse = policy == Policy::Diverse;
    let group = profile(seed);
    let mut p: Position = INITIAL.parse().unwrap();
    let mut rng = Xoshiro256StarStar::seed_from_u64(seed);
    let mut moves = Vec::new();
    let mut fallbacks = 0;
    let mut sampled = Vec::new();
    let mut searches = Vec::new();
    let opening = match policy {
        Policy::Arena => OPENING,
        Policy::Standard => 4,
        Policy::Diverse => [4, 12, 20, 8, 16][group as usize],
    };
    let (score, reason) = loop {
        let list = legal(&p);
        if list.size == 0 {
            break (if p.side == Side::Black { 0.0 } else { 1.0 }, "no_moves");
        }
        if let Some(result) = p.repetition() {
            break match result {
                Repetition::Draw => (0.5, "repetition"),
                Repetition::PerpetualCheck { loser } => (
                    if loser == Side::Black { 0.0 } else { 1.0 },
                    "perpetual_check",
                ),
            };
        }
        if moves.len() == LIMIT {
            break (0.5, "limit");
        }
        let model = if p.side == Side::Black { black } else { white };
        let ply = moves.len();
        let mut search = None;
        let selected = if ply < opening {
            Some(if diverse && group >= 2 {
                opening_move(&p, &list, &mut rng, group)
            } else {
                list.at(rng.gen_range(0..list.size)).mv
            })
        } else if diversify
            && (ply < opening + 12
                || (ply < opening + 36 && rng.gen_bool(0.1))
                || (diverse && group != 0 && ply < 160 && rng.gen_bool(0.05)))
        {
            let top =
                search_candidates(&mut p, nodes, if ply < opening + 12 { 4 } else { 3 }, model);
            let mv = sample(&top, &mut rng);
            if mv.is_some() {
                sampled.push(ply);
            }
            mv
        } else {
            search_nodes(&mut p, nodes, model).map(|info| {
                search = Some((info.value, info.depth));
                info.mv
            })
        };
        if diverse {
            searches.push(search);
        }
        let mv = selected.unwrap_or_else(|| {
            // No completed iteration. Use a deterministic one-ply static search.
            fallbacks += 1;
            list.slice(0)
                .iter()
                .max_by_key(|m| {
                    p.do_move(m.mv, None);
                    let score = -p
                        .repetition()
                        .map_or_else(|| model.evaluate(&p), |result| result.score(p.side));
                    p.undo_move(m.mv);
                    score
                })
                .unwrap()
                .mv
        });
        moves.push(move_to_mfen(mv, p.side));
        p.do_move(mv, None);
    };
    let mut game = json!({"startpos":INITIAL,"seed":seed,"nodes":nodes,"opening":opening,"moves":moves,"black_score":score,"reason":reason,"fallbacks":fallbacks});
    if diverse {
        game["profile"] = json!(group);
        game["searches"] = json!(searches);
    }
    if diversify {
        game["teacher"] = json!("stage5");
        game["sampled"] = json!(sampled);
    }
    game
}

fn model(path: &str) -> Result<Evaluator, Box<dyn Error>> {
    let data = fs::read(path)?;
    if data.starts_with(b"ALXNNUE") {
        Ok(Evaluator::Neural(Box::new(Network::load(&data)?)))
    } else {
        Ok(Evaluator::new(serde_json::from_slice(&data)?))
    }
}

fn check(path: &str, reference: &str) -> Result<(), Box<dyn Error>> {
    let net = Network::load(&fs::read(path)?)?;
    let mut accumulator = net.accumulator();
    let mut max_error = 0f32;
    let mut count = 0;
    for row in fs::read_to_string(reference)?.lines() {
        let (us, them, score): (Vec<usize>, Vec<usize>, f32) = serde_json::from_str(row)?;
        let actual = accumulator.predict(&us, &them)?;
        let fresh = net.accumulator().predict(&us, &them)?;
        if (actual - fresh).abs() > 0.001 {
            return Err(format!("Accumulator mismatch at row {count}").into());
        }
        let diff = (actual - score).abs();
        if !diff.is_finite() || diff > 0.05 {
            return Err(format!("NNUE mismatch at row {count}: {diff}").into());
        }
        max_error = max_error.max(diff);
        count += 1;
    }
    if count == 0 {
        return Err("Empty reference".into());
    }
    println!("Verified {count} predictions, maximum absolute error {max_error}");
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["geometry"] || args == ["geometry", "threats"] {
        return geometry::convert(args.len() == 2);
    }
    if args.len() == 3 && args[0] == "check" {
        return check(&args[1], &args[2]);
    }
    if args.len() == 4 && matches!(args[0].as_str(), "label" | "label-mixed") {
        return dataset::generate(
            &args[1],
            args[2].parse()?,
            args[3].parse()?,
            args[0] == "label-mixed",
        )
        .map_err(|e| e.to_string().into());
    }
    if args.first().is_some_and(|a| a == "extract") {
        return match args.len() {
            2 => extract(&args[1], &DEFAULT),
            3 => extract(
                &args[1],
                &Evaluator::new(serde_json::from_str(&fs::read_to_string(&args[2])?)?),
            ),
            _ => Err("alex-trainer extract GAMES.jsonl [WEIGHTS.json]".into()),
        };
    }
    let usage = concat!(
        "alex-trainer selfplay|generate|diverse GAMES NODES SEED THREADS | ",
        "arena PAIRS NODES SEED THREADS MODEL [OPPONENT] | ",
        "label|label-mixed GAMES.jsonl NODES THREADS | check NETWORK REFERENCES.jsonl | ",
        "geometry [threats] | extract GAMES.jsonl [WEIGHTS.json]"
    );
    let candidate = match args.first().map(String::as_str) {
        Some("arena") if matches!(args.len(), 6 | 7) => Some(model(&args[5])?),
        Some("selfplay" | "generate" | "diverse") if args.len() == 5 => None,
        _ => return Err(usage.into()),
    };
    let games = args[1].parse::<usize>()?;
    let nodes = args[2].parse::<u64>()?;
    let seed = args[3].parse::<u64>()?;
    let threads = args[4].parse::<usize>()?.min(games);
    if threads == 0 || nodes == 0 || seed.checked_add(games as u64 - 1).is_none() {
        return Err(usage.into());
    }
    let candidate = candidate.as_ref();
    let opponent = args.get(6).map(|path| model(path)).transpose()?;
    let opponent = opponent.as_ref().unwrap_or_else(|| &DEFAULT);
    let policy = match args[0].as_str() {
        "generate" => Policy::Standard,
        "diverse" => Policy::Diverse,
        _ => Policy::Arena,
    };
    // Long games otherwise stall the entire shard after other workers finish.
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..threads {
            let next = &next;
            thread::Builder::new()
                .stack_size(16 << 20)
                .spawn_scoped(scope, move || loop {
                    let id = next.fetch_add(1, Ordering::Relaxed);
                    if id >= games {
                        break;
                    }
                    let seed = seed + id as u64;
                    if let Some(model) = candidate {
                        for (color, black, white) in
                            [("b", model, opponent), ("w", opponent, model)]
                        {
                            let mut game = play(seed, nodes, black, white, Policy::Arena);
                            game["candidate"] = json!(color);
                            println!("{game}");
                        }
                    } else {
                        let player = match policy {
                            Policy::Standard | Policy::Diverse => &STAGE5,
                            Policy::Arena => &DEFAULT,
                        };
                        println!("{}", play(seed, nodes, player, player, policy));
                    }
                })
                .unwrap();
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampling_respects_the_score_cutoff_and_handles_empty_iterations() {
        let mut rng = Xoshiro256StarStar::seed_from_u64(123);
        assert_eq!(sample(&[], &mut rng), None);
        for _ in 0..100 {
            assert_eq!(sample(&[(1, 100), (2, -101)], &mut rng), Some(1));
        }
    }

    #[test]
    fn older_games_keep_their_one_arrow_start() {
        assert_eq!(game_start(&json!({})).unwrap(), LEGACY_START);
        assert!(game_start(&json!({"startpos":42})).is_err());
    }

    #[test]
    fn recorded_game_replays_and_is_repeatable() {
        let game = play(1003, 2000, &DEFAULT, &DEFAULT, Policy::Arena);
        assert_eq!(game["startpos"], INITIAL);
        assert_eq!(game, play(1003, 2000, &DEFAULT, &DEFAULT, Policy::Arena));
        let mut p: Position = game_start(&game).unwrap().parse().unwrap();
        for text in game["moves"].as_array().unwrap() {
            let mv = p.read_move(text.as_str().unwrap().to_owned()).unwrap();
            assert!(legal(&p).slice(0).iter().any(|m| m.mv == mv));
            p.do_move(mv, None);
        }
        assert_eq!(game["reason"], "no_moves");
        assert_eq!(legal(&p).size, 0);
        assert_eq!(
            game["black_score"],
            if p.side == Side::Black { 0.0 } else { 1.0 }
        );
    }
}
