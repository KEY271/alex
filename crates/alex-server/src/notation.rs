use alex::{
    position::{Position, Repetition},
    types::{
        get_capture, get_from, get_move_type, get_pt, get_to, is_demise, Move, MoveType, PieceType,
        Side, Square, MOVE_DEMISE,
    },
};
use serde::Serialize;

#[derive(Clone, Serialize)]
pub struct Notation {
    pub text: String,
    pub description: String,
}

fn piece(pt: PieceType) -> &'static str {
    match pt {
        PieceType::Light => "歩",
        PieceType::Heavy => "重",
        PieceType::King => "王",
        PieceType::Prince => "子",
        PieceType::General => "将",
        PieceType::Knight => "騎",
        PieceType::Arrow => "矢",
        PieceType::Archer0 | PieceType::Archer1 | PieceType::Archer2 => "弓",
        PieceType::None => unreachable!(),
    }
}

fn square(sq: Square) -> String {
    sq.to_string().to_ascii_lowercase()
}

fn mover(p: &Position, mv: Move) -> &'static str {
    piece(p.grid[get_from(mv) as usize].pt())
}

// Prefer the file, then the rank, then the full origin. Only legal alternatives
// with the same action and crown transfer can make the notation ambiguous.
fn origin(p: &Position, mv: Move, legal: &[Move]) -> String {
    let from = get_from(mv);
    let mut ambiguous = false;
    let mut same_file = false;
    let mut same_rank = false;
    for &other in legal {
        if other == MOVE_DEMISE
            || get_to(other) != get_to(mv)
            || get_move_type(other) != get_move_type(mv)
            || is_demise(other) != is_demise(mv)
            || get_from(other) == from
            || mover(p, other) != mover(p, mv)
        {
            continue;
        }
        ambiguous = true;
        let other = get_from(other) as usize;
        same_file |= other % 8 == from as usize % 8;
        same_rank |= other / 8 == from as usize / 8;
    }
    if !ambiguous {
        return String::new();
    }
    let name = square(from);
    if !same_file {
        name[..1].into()
    } else if !same_rank {
        name[1..].into()
    } else {
        name
    }
}

fn action(p: &Position, mv: Move, legal: &[Move]) -> (String, String) {
    if mv == MOVE_DEMISE {
        return ("譲位".into(), "譲位".into());
    }
    let to = square(get_to(mv));
    let kind = get_move_type(mv);
    if kind == MoveType::Drop {
        let pt = get_pt(mv);
        let name = match pt {
            PieceType::Archer0 => "弓0",
            PieceType::Archer1 => "弓1",
            PieceType::Archer2 => "弓2",
            _ => piece(pt),
        };
        return (format!("{name}打{to}"), format!("{to}に{name}を打つ"));
    }
    if kind == MoveType::Supply {
        return (format!("補{to}"), format!("{to}の弓に持ち駒の矢を補給"));
    }
    let from = square(get_from(mv));
    let source = origin(p, mv, legal);
    let capture = get_capture(mv);
    let cross = if capture == PieceType::None { "" } else { "×" };
    let (symbol, mut description) = match kind {
        MoveType::Normal => (
            mover(p, mv),
            format!("{from}の{}を{to}に移動", mover(p, mv)),
        ),
        MoveType::Shoot => ("射", format!("{from}の弓から{to}に射撃")),
        MoveType::Return => ("回", format!("{from}の矢を{to}の弓に回収")),
        _ => unreachable!(),
    };
    if capture != PieceType::None {
        description.push_str(&format!("し、相手の{}を取る", piece(capture)));
    }
    (format!("{symbol}{source}{cross}{to}"), description)
}

/// Apply one legal move, using the position before it for disambiguation
/// and the position after it for check and mate.
pub fn play(p: &mut Position, mv: Move, legal: &[Move]) -> Notation {
    let (mark, side) = match p.side {
        Side::Black => ("▲", "先手"),
        Side::White => ("△", "後手"),
    };
    let (mut text, mut description) = action(p, mv, legal);
    if is_demise(mv) && mv != MOVE_DEMISE {
        text.insert(0, '譲');
        description.insert_str(0, "譲位して");
    }
    p.do_move(mv, None);
    if p.checkers() != 0 {
        if p.playable_moves().is_empty() {
            text.push('#');
            description.push_str("（詰み）");
        } else {
            text.push('+');
            description.push_str("（王手）");
        }
    }
    Notation {
        text: format!("{mark}{text}"),
        description: format!("{side}、{description}"),
    }
}

/// Resolve a saved label using the same disambiguation and check markers as play.
pub fn play_text(p: &mut Position, text: &str, legal: &[Move]) -> Option<(Move, Notation)> {
    let action = text.trim_end_matches(['+', '#']);
    for &mv in legal {
        if mv != MOVE_DEMISE && !action.ends_with(&square(get_to(mv))) {
            continue;
        }
        let label = play(p, mv, legal);
        if label.text == text {
            return Some((mv, label));
        }
        p.undo_move(mv);
    }
    None
}

pub fn outcome(p: &Position, no_moves: bool) -> Option<&'static str> {
    let loser = match p.repetition() {
        Some(Repetition::Draw) => return Some("千日手"),
        Some(Repetition::PerpetualCheck { loser }) => loser,
        None if no_moves => p.side,
        None => return None,
    };
    Some(if loser == Side::Black {
        "後手勝ち"
    } else {
        "先手勝ち"
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alex::types::move_to_mfen;

    // Each example starts from the same position.
    fn check(start: &str, examples: &[(&str, &str)]) {
        let position: Position = start.parse().unwrap();
        let legal = position.playable_moves();
        for &(name, expected) in examples {
            let mv = legal
                .iter()
                .copied()
                .find(|&mv| move_to_mfen(mv, position.side) == name)
                .unwrap_or_else(|| panic!("Illegal move {name} in {start}"));
            assert_eq!(
                play(&mut position.clone(), mv, &legal).text,
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn prefer_file_then_rank_then_both() {
        check(
            "7k/8/8/1N6/8/2l5/8/1N1NK3 b - 0 0",
            &[
                ("B1C3", "▲騎b1×c3"),
                ("B5C3", "▲騎5×c3"),
                ("D1C3", "▲騎d×c3"),
            ],
        );
    }

    #[test]
    fn a_pin_can_disappear_with_a_crown_transfer() {
        check(
            "1b5k/8/8/8/8/8/1N1N4/1K5P b - 0 0",
            &[
                ("D2C4", "▲騎c4"),
                ("D2C4D", "▲譲騎dc4"),
                ("B2C4D", "▲譲騎bc4"),
            ],
        );
    }

    #[test]
    fn arrows_and_archers() {
        check(
            "6k1/8/8/8/8/2C5/8/2B4K b - 0 0",
            &[
                ("C1C2", "▲弓1c2"),
                ("C3C2", "▲弓3c2"),
                ("C1C2S", "▲射1c2"),
                ("C3C2S", "▲射3c2"),
            ],
        );
        check(
            "7k/8/8/8/8/8/R1A1R3/7K b R 0 0",
            &[
                ("A2C2", "▲回ac2"),
                ("E2C2", "▲回ec2"),
                ("C2R", "▲補c2"),
                ("D2R", "▲矢打d2"),
            ],
        );
        check(
            "3k4/8/8/8/8/8/8/B3K3 b R2Al 0 0",
            &[
                ("A1A2", "▲弓a2"),
                ("A1A2S", "▲射a2"),
                ("F3A", "▲弓0打f3"),
                ("F3B", "▲弓1打f3"),
                ("F3C", "▲弓2打f3"),
            ],
        );
    }

    #[test]
    fn mate_includes_transfer_defenses() {
        check("k7/3N4/1K6/3N4/8/8/8/8 b - 0 0", &[("D5C7", "▲騎c7#")]);
        check("k6p/3N4/1K6/3N4/8/8/8/8 b - 0 0", &[("D5C7", "▲騎c7+")]);
    }
}
