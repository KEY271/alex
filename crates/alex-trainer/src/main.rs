use alex::{
    eval::{Evaluator, DEFAULT},
    movegen::{GenType, MoveList},
    position::Position,
    search::search_nodes,
    types::{move_to_mfen, Side},
};
use rand::{Rng, SeedableRng};
use rand_xoshiro::Xoshiro256StarStar;
use serde_json::{json, Value};
use std::{collections::HashMap, env, error::Error, fs, thread};

const START: &str = "bngkpgnb/llhhhhll/8/8/8/8/LLHHHHLL/BNGPKGNB b - 0 0";
const OPENING: usize = 8;
const LIMIT: usize = 300;

fn extract(path: &str, model: &Evaluator) -> Result<(), Box<dyn Error>> {
    use alex::{
        eval::{training_features, DEFAULT_WEIGHTS},
        search::quiet_for_training,
    };
    use std::io::{BufRead, BufReader};
    println!("{}", json!({"default":DEFAULT_WEIGHTS}));
    for line in BufReader::new(fs::File::open(path)?).lines() {
        let game: Value = serde_json::from_str(&line?)?;
        let mut p: Position = START.parse()?;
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
                && quiet_for_training(&mut p)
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
            json!({"seed":game["seed"],"score":game["black_score"],"rows":rows})
        );
    }
    Ok(())
}

fn legal(p: &Position) -> MoveList {
    let mut list = MoveList::new();
    list.generate(p, GenType::Legal);
    list
}

fn play(seed: u64, nodes: u64, black: &Evaluator, white: &Evaluator) -> Value {
    let mut p: Position = START.parse().unwrap();
    let mut rng = Xoshiro256StarStar::seed_from_u64(seed);
    let mut history = HashMap::new();
    let mut moves = Vec::new();
    let mut fallbacks = 0;
    let (score, reason) = loop {
        let list = legal(&p);
        if list.size == 0 {
            break (if p.side == Side::Black { 0.0 } else { 1.0 }, "no_moves");
        }
        let count = history.entry(p.zobrist_key()).or_insert(0);
        *count += 1;
        if *count == 4 {
            break (0.5, "repetition");
        }
        if moves.len() == LIMIT {
            break (0.5, "limit");
        }
        let model = if p.side == Side::Black { black } else { white };
        let mv = if moves.len() < OPENING {
            list.at(rng.gen_range(0..list.size)).mv
        } else if let Some(info) = search_nodes(&mut p, nodes, model) {
            info.mv
        } else {
            // No completed iteration. Use a deterministic one-ply static search.
            fallbacks += 1;
            list.slice(0)
                .iter()
                .max_by_key(|m| {
                    p.do_move(m.mv, None);
                    let score = -model.evaluate(&p);
                    p.undo_move(m.mv);
                    score
                })
                .unwrap()
                .mv
        };
        moves.push(move_to_mfen(mv, p.side));
        p.do_move(mv, None);
    };
    json!({"seed":seed,"nodes":nodes,"opening":OPENING,"moves":moves,"black_score":score,"reason":reason,"fallbacks":fallbacks})
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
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
    let usage="alex-trainer selfplay GAMES NODES SEED THREADS | arena PAIRS NODES SEED THREADS WEIGHTS.json";
    let candidate = match args.first().map(String::as_str) {
        Some("arena") if args.len() == 6 => Some(Evaluator::new(serde_json::from_str(
            &fs::read_to_string(&args[5])?,
        )?)),
        Some("selfplay") if args.len() == 5 => None,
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
    thread::scope(|scope| {
        for t in 0..threads {
            thread::Builder::new()
                .stack_size(16 << 20)
                .spawn_scoped(scope, move || {
                    for id in (t..games).step_by(threads) {
                        let seed = seed + id as u64;
                        if let Some(model) = candidate {
                            for (color, black, white) in
                                [("b", model, &*DEFAULT), ("w", &*DEFAULT, model)]
                            {
                                let mut game = play(seed, nodes, black, white);
                                game["candidate"] = json!(color);
                                println!("{game}");
                            }
                        } else {
                            println!("{}", play(seed, nodes, &DEFAULT, &DEFAULT));
                        }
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
    fn recorded_game_replays_and_is_repeatable() {
        let game = play(1003, 2000, &DEFAULT, &DEFAULT);
        assert_eq!(game, play(1003, 2000, &DEFAULT, &DEFAULT));
        let mut p: Position = START.parse().unwrap();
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
