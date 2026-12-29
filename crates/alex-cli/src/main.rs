use alex::{
    position::{Position, Repetition},
    search::{search_with_progress, SearchInfo},
    types::{move_to_mfen, Side},
};
use nom::{
    branch::alt,
    bytes::complete::{is_a, tag},
    character::complete::{space0, space1, u32},
    combinator::{opt, rest, value, verify},
    number::complete::double,
    sequence::preceded,
    IResult,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

enum Command {
    UMI,
    IsReady,
    NewGame,
    Position(String, Vec<String>),
    Go(Option<f64>, Option<u32>, bool),
    Perft(usize, bool),
}

fn umi(s: &str) -> IResult<&str, Command> {
    let (s, _) = tag("umi")(s)?;
    Ok((s, Command::UMI))
}

fn isready(s: &str) -> IResult<&str, Command> {
    let (s, _) = tag("isready")(s)?;
    Ok((s, Command::IsReady))
}

fn new_game(s: &str) -> IResult<&str, Command> {
    let (s, _) = tag("uminewgame")(s)?;
    Ok((s, Command::NewGame))
}

fn mfen(s: &str) -> IResult<&str, String> {
    let (s, _) = tag("mfen")(s)?;
    let (s, _) = space1(s)?;
    let (s, board) = is_a("12345678/LHKPGNRABClhkpgnrabc")(s)?;
    let (s, _) = space1(s)?;
    let (s, side) = alt((tag("b"), tag("w")))(s)?;
    let (s, _) = space1(s)?;
    let (s, hand) = is_a("12345678-LHKPGNRAlhkpgnra")(s)?;
    let (s, _) = space1(s)?;
    let (s, demise_black) = alt((tag("0"), tag("1"), tag("2")))(s)?;
    let (s, _) = space1(s)?;
    let (s, demise_white) = alt((tag("0"), tag("1"), tag("2")))(s)?;
    Ok((
        s,
        format!(
            "{} {} {} {} {}",
            board, side, hand, demise_black, demise_white
        ),
    ))
}

fn position(s: &str) -> IResult<&str, Command> {
    let startpos = alex::position::INITIAL.to_string();
    let (s, _) = tag("position")(s)?;
    let (s, _) = space1(s)?;
    let (s, mfen) = alt((value(startpos, tag("startpos")), mfen))(s)?;
    let (s, _) = space1(s)?;
    let (s, _) = tag("moves")(s)?;
    let (s, moves) = opt(preceded(space1, rest))(s)?;
    let moves = moves
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    Ok((s, Command::Position(mfen, moves)))
}

fn replay(mfen: &str, moves: &[String]) -> Result<Position, String> {
    let mut p: Position = mfen.parse()?;
    if p.is_attacked(p.crown_sq(!p.side), !p.side) {
        return Err("The previous player left the crown in check.".into());
    }
    for name in moves {
        if p.repetition().is_some() {
            return Err("info string game ended by repetition".into());
        }
        let mv = p
            .playable_moves()
            .into_iter()
            .find(|&mv| move_to_mfen(mv, p.side) == *name)
            .ok_or_else(|| format!("illegal move: {name}"))?;
        p.do_move(mv, None);
    }
    Ok(p)
}

fn go(s: &str) -> IResult<&str, Command> {
    let (s, _) = tag("go")(s)?;
    let (s, _) = space1(s)?;
    let (s, time) = alt((
        value(None, tag("infinite")),
        nom::combinator::map(double, Some),
    ))(s)?;
    let (s, multipv) = opt(preceded(
        preceded(space1, tag("multipv")),
        preceded(space1, verify(u32, |n| *n > 0)),
    ))(s)?;
    let (s, stats) = opt(preceded(space1, tag("stats")))(s)?;
    Ok((s, Command::Go(time, multipv, stats.is_some())))
}

fn perft(s: &str) -> IResult<&str, Command> {
    let (s, _) = tag("perft")(s)?;
    let (s, _) = space1(s)?;
    let (s, depth) = u32(s)?;
    let (s, _) = space0(s)?;
    let (s, debug) = opt(tag("debug"))(s)?;
    Ok((s, Command::Perft(depth as usize, debug.is_some())))
}

fn command(s: &str) -> IResult<&str, Command> {
    alt((new_game, umi, isready, position, go, perft))(s)
}

fn print_progress(info: &SearchInfo, side: Side) {
    for (rank, (mv, score, line)) in info.variations().enumerate() {
        let mut turn = side;
        let moves = std::iter::once(mv)
            .chain(line)
            .map(|&m| {
                let name = move_to_mfen(m, turn);
                turn = !turn;
                name
            })
            .collect::<Vec<_>>();
        println!(
            "info depth {} seldepth {} multipv {} score cp {} nodes {} nps {} time {} hashfull {} pv {}",
            info.depth, info.seldepth, rank + 1, score, info.nodes, info.nps,
            info.elapsed.as_millis(), info.hashfull, moves.join(" ")
        );
    }
}

fn run_search(
    position: &mut Position,
    time: Option<f64>,
    multipv: Option<u32>,
    stats: bool,
    stop: &AtomicBool,
) {
    let side = position.side;
    let mv = search_with_progress(
        position,
        time,
        multipv.unwrap_or(1) as usize,
        || stop.load(Ordering::Relaxed),
        |info| {
            if multipv.is_some() || time.is_none() {
                print_progress(info, side);
            }
        },
    );
    if let Some(info) = mv {
        if stats {
            println!(
                "info stats {}",
                serde_json::json!({
                    "iterations": info.iterations,
                    "stats": info.stats,
                    "nodes": info.nodes,
                    "rates": info.rates(),
                })
            );
        }
        if multipv.is_none() && time.is_some() {
            println!(
                "info depth {} seldepth {} nodes {} nps {} time {} hashfull {}",
                info.depth,
                info.seldepth,
                info.nodes,
                info.nps,
                info.elapsed.as_millis(),
                info.hashfull
            );
            println!("info score cp {}", info.value);
        }
        println!("bestmove {}", move_to_mfen(info.mv, position.side));
    } else if stop.load(Ordering::Relaxed) {
        println!("bestmove none");
    } else {
        println!("bestmove resign");
    }
}

struct Running {
    stop: Arc<AtomicBool>,
    worker: std::thread::JoinHandle<()>,
    unlimited: bool,
}

fn main() {
    let mut running: Option<Running> = None;
    let mut position = None;
    loop {
        let mut input = String::new();
        let eof = std::io::stdin().read_line(&mut input).unwrap() == 0;
        let input = input.trim();
        // Preserve sequential command processing and finish timed searches at EOF.
        if let Some(search) = running.take() {
            if input == "stop" || search.unlimited {
                search.stop.store(true, Ordering::Relaxed);
            }
            search.worker.join().unwrap();
        }
        if eof {
            break;
        }
        if input == "stop" {
            continue;
        }
        if let Ok(("", cmd)) = command(input) {
            match cmd {
                Command::UMI => println!("umiok"),
                Command::IsReady => println!("readyok"),
                Command::NewGame => {}
                Command::Position(mfen, moves) => match replay(&mfen, &moves) {
                    Ok(p) => position = Some(p),
                    Err(error) => println!("{error}"),
                },
                Command::Go(time, multipv, stats) => {
                    if let Some(position) = &mut position {
                        if let Some(result) = position.repetition() {
                            let outcome = match result {
                                Repetition::Draw => "draw",
                                Repetition::PerpetualCheck { loser } if loser == position.side => {
                                    "resign"
                                }
                                Repetition::PerpetualCheck { .. } => "win",
                            };
                            println!("bestmove {outcome}");
                            continue;
                        }
                        let mut board = position.clone();
                        let stop = Arc::new(AtomicBool::new(false));
                        let signal = stop.clone();
                        let worker = std::thread::spawn(move || {
                            run_search(&mut board, time, multipv, stats, &signal);
                        });
                        running = Some(Running {
                            stop,
                            worker,
                            unlimited: time.is_none(),
                        });
                    }
                }
                Command::Perft(depth, debug) => {
                    if let Some(position) = &mut position {
                        let nodes = alex::perft::perft(position, depth, debug);
                        println!("nodes: {}", nodes);
                    }
                }
            }
        } else {
            println!("unknown command: {}", input);
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(input: &str) -> Result<Position, String> {
        let ("", Command::Position(mfen, moves)) = command(input).unwrap() else {
            panic!("Incomplete position command: {input}");
        };
        replay(&mfen, &moves)
    }

    #[test]
    fn statistics_are_opt_in() {
        assert!(matches!(
            command("go infinite multipv 4"),
            Ok(("", Command::Go(None, Some(4), false)))
        ));
        assert!(matches!(
            command("go 2 multipv 3 stats"),
            Ok(("", Command::Go(Some(2.0), Some(3), true)))
        ));
        assert!(!matches!(command("go 2 multipv 0"), Ok(("", _))));
        assert!(matches!(
            command("go 5"),
            Ok(("", Command::Go(Some(5.0), None, false)))
        ));
        assert!(matches!(
            command("go 0.5 stats"),
            Ok(("", Command::Go(Some(0.5), None, true)))
        ));
    }

    #[test]
    fn rejects_illegal_moves_and_invalid_tokens() {
        for (mfen, name) in [
            ("k7/8/8/8/4H3/8/8/4K3 b - 0 0", "E4E2"),
            ("k7/8/8/8/8/8/8/4K3 b H 0 0", "E6H"),
            ("k7/8/8/8/8/8/8/4K3 w h 0 0", "E3h"),
            ("k7/8/8/8/8/8/8/4K3 b - 0 0", "D"),
            ("k2b4/8/8/8/8/8/8/3PK3 b - 0 0", "D"),
            ("k7/8/8/8/8/8/8/3PK3 b - 2 0", "D"),
            ("k3b3/8/8/8/8/8/8/L3K3 b - 0 0", "A1A2"),
            ("3k4/8/8/8/8/8/8/B3K3 b R 0 0", "A1H"),
            ("3k4/8/8/8/8/8/8/B3K3 b R 0 0", "A1A2S!"),
        ] {
            assert_eq!(
                setup(&format!("position mfen {mfen} moves {name}")).err(),
                Some(format!("illegal move: {name}"))
            );
        }
        assert!(setup("position startpos moves B1A3 bad").is_err());
        assert!(setup("position mfen 8/8/8/8/8/8/8/8 b - 0 0 moves").is_err());
        assert!(setup("position mfen k7/8/8/8/8/8/8/B3K3 b - 0 0 moves").is_err());
    }

    #[test]
    fn full_move_notation_and_crown_transfers() {
        let p = setup("position mfen 3k4/8/8/8/8/8/8/B3K3 b Rl 0 0 moves A1R F6l").unwrap();
        assert_eq!(p.to_string(), "3k4/8/5l2/8/8/8/8/C3K3 b - 0 0");
        let base = "position mfen 3kb3/8/8/8/8/8/8/B2PK3 b - 0 0 moves";
        let combined = setup(&format!("{base} A1A2SD")).unwrap();
        let separate = setup(&format!("{base} D A1A2S")).unwrap();
        assert_eq!(combined.to_string(), "3kb3/8/8/8/8/8/R7/A2PK3 w - 1 0");
        assert_eq!(combined.to_string(), separate.to_string());
        assert!(setup("position startpos moves D A2A3").is_ok());
        let pinned = "position mfen k2bb3/8/8/8/8/8/4G3/3PK3 b - 0 0 moves";
        assert!(setup(&format!("{pinned} D E2D2")).is_err());
        assert!(setup(&format!("{pinned} E2F2D")).is_err());
        let saved = setup(&format!("{pinned} E2D2D")).unwrap();
        assert_eq!(saved.to_string(), "k2bb3/8/8/8/8/8/3G4/3PK3 w - 1 0");
    }
}
