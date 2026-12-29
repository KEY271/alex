import { useState } from "react";
import { Analysis, Game } from "../utils/connect";
import { PieceType, Position, Side, sideName, square, squares } from "../utils/game";
import CandidateArrows from "./CandidateArrows";
import Dialog from "./Dialog";
import Piece from "./Piece";

type Props = {
    game: Pick<Game, "moves" | "current" | "legal">;
    position: Position;
    flipped: boolean;
    variations?: Analysis["variations"];
    disabled: boolean;
    play?: (move: string) => void;
};

const handPieces = [
    [PieceType.Archer0, "A", "弓"],
    [PieceType.Arrow, "R", "矢"],
    [PieceType.Knight, "N", "騎"],
    [PieceType.General, "G", "将"],
    [PieceType.Heavy, "H", "重"],
    [PieceType.Light, "L", "歩"]
] as const;

function option(action: string) {
    const move = action.replace(/D$/, "");
    if (move.length === 3) return "矢 " + "ABC".indexOf(move[2].toUpperCase()) + " 本";
    return move.endsWith("S") ? "射撃" : "移動";
}

export default function Board({ game, position, play, flipped, disabled, variations }: Props) {
    const [transfer, setTransfer] = useState(false);
    const [selected, select] = useState("");
    const [choices, setChoices] = useState<string[]>([]);
    const last = squares(game.moves[game.current - 1] ?? "");
    const targets = new Map<string, string[]>();
    for (const action of game.legal) {
        if (!selected || action === "D" || action.endsWith("D") !== transfer) continue;
        const move = transfer ? action.slice(0, -1) : action;
        const drop = move.length === 3;
        const source = drop ? move[2].toUpperCase().replace(/[BC]/, "A") : move.slice(0, 2);
        if (source !== selected) continue;
        const dest = drop ? move.slice(0, 2) : move.slice(2, 4);
        targets.set(dest, [...(targets.get(dest) ?? []), action]);
    }

    const top = flipped ? Side.Black : Side.White;
    const bottom = flipped ? Side.White : Side.Black;
    const board = Array.from({ length: 64 }, (_, i) => {
        const index = flipped ? 63 - i : i;
        const iy = 7 - Math.floor(index / 8);
        const j = iy * 8 + (index % 8);
        const coord = square(j);
        const [pt, side] = position.board[j];
        const options = targets.get(coord);
        const onClick = () => {
            if (options) {
                if (options.length === 1) play?.(options[0]);
                else setChoices(options);
            } else select(side === position.side && selected !== coord ? coord : "");
        };

        const demise = side == Side.None ? 0 : position.demise[side - 1];
        return (
            <div
                key={j}
                data-border={Math.floor(i / 8) === 2 || Math.floor(i / 8) === 4}
                className="box-border border-b-2 border-r-2 border-black bg-[bisque] data-[border=true]:border-b-red-600">
                <button
                    aria-label={coord}
                    disabled={disabled || !play}
                    onClick={onClick}
                    data-rev={side === top}
                    data-piece={!!play && (side == position.side || !!options)}
                    data-selected={selected === coord}
                    data-movable={!!options}
                    data-history={!selected && last.includes(coord)}
                    className="flex aspect-square h-full w-full select-none items-center justify-center border-2
                        border-[bisque] data-[rev=true]:rotate-180 data-[piece=true]:cursor-pointer
                        data-[history=true]:border-[lightsalmon] data-[movable=true]:border-[darksalmon]
                        data-[selected=true]:border-red-500 data-[history=true]:bg-[lightsalmon]
                        data-[movable=true]:bg-[darksalmon]">
                    {pt == PieceType.None ? <></> : <Piece pt={pt} demise={demise} />}
                </button>
            </div>
        );
    });
    const file = [...(flipped ? "HGFEDCBA" : "ABCDEFGH")].map((v, i) => {
        return (
            <div key={i} className="flex select-none items-center justify-center">
                {v}
            </div>
        );
    });
    const rank = Array(8)
        .fill(0)
        .map((_, i) => {
            return (
                <div key={i} className="flex select-none items-center justify-center">
                    {flipped ? i + 1 : 8 - i}
                </div>
            );
        });
    const hand = (side: Side) => {
        const counts = side === Side.Black ? position.hand_black : position.hand_white;
        return handPieces.map(([pt, code, name]) => {
            const n = counts[pt];
            return (
                <button
                    key={pt}
                    aria-label={name}
                    disabled={disabled || !play || !n || side !== position.side}
                    data-selected={side === position.side && selected === code}
                    className="flex w-fit data-[selected=true]:bg-red-500"
                    onClick={() => select(selected === code ? "" : code)}>
                    <div className="aspect-square h-full border-2 border-transparent">
                        {n > 0 && <Piece pt={pt} demise={0} />}
                    </div>
                    <div className="h-full w-5 text-base">{n > 1 ? n : ""}</div>
                </button>
            );
        });
    };
    const demise = (side: Side) => {
        const unavailable = disabled || side !== position.side || !game.legal.some((m) => m !== "D" && m.endsWith("D"));
        const active = transfer && side === position.side;
        return (
            <button
                data-rev={side === top}
                disabled={unavailable}
                aria-pressed={active}
                className="border border-black bg-gray-200 p-1 aria-pressed:bg-[lightsalmon] data-[rev=true]:rotate-180
                    hover:[&:not([disabled])]:bg-[lightsalmon]"
                onClick={() => {
                    select("");
                    setTransfer(!transfer);
                }}>
                {active ? "取消" : "譲位"}
            </button>
        );
    };
    return (
        <>
            {play && (
                <Dialog
                    text={selected === "A" ? "弓に装填する矢の本数" : "移動または射撃を選択"}
                    isOpen={choices.length > 0}
                    onClose={() => setChoices([])}
                    candidates={[...choices.map((move): [string, string] => [option(move), move]), ["取消", ""]]}
                    action={(move) => () => {
                        setChoices([]);
                        if (move) play(move);
                    }}
                />
            )}
            <div className="board-layout flex w-fit gap-2">
                <div className="flex h-full rotate-180 flex-col justify-end gap-1">
                    <div
                        data-show={position.side === top}
                        className="rotate-180 border border-black bg-blue-700 text-center text-white
                            data-[show=false]:hidden">
                        {sideName(top)}番
                    </div>
                    <div className="rotate-180 border border-black bg-white px-1">{flipped ? "☗ 先手" : "☖ 後手"}</div>
                    {play && demise(top)}
                    <div className="hand grid h-[calc((100%-40px)/8*6)] w-fit grid-rows-6 bg-[goldenrod]">
                        {hand(top)}
                    </div>
                </div>
                <div className="flex aspect-square h-full flex-col bg-[bisque]">
                    <div className="grid h-5 w-full grid-cols-8 px-5">{file}</div>
                    <div className="flex w-fit flex-grow">
                        <div className="grid h-full w-5 grid-rows-8">{rank}</div>
                        <div
                            className="relative box-border grid aspect-square h-full flex-grow grid-cols-8 grid-rows-8
                                border-l-2 border-t-2 border-black">
                            {board}
                            {variations && <CandidateArrows variations={variations} flipped={flipped} />}
                        </div>
                        <div className="grid h-full w-5 grid-rows-8">{rank}</div>
                    </div>
                    <div className="grid h-5 w-full grid-cols-8 px-5">{file}</div>
                </div>
                <div className="flex h-full flex-col justify-end gap-1">
                    <div
                        data-show={position.side === bottom}
                        className="border border-black bg-blue-700 text-center text-white data-[show=false]:hidden">
                        {sideName(bottom)}番
                    </div>
                    <div className="border border-black bg-white px-1">{flipped ? "☖ 後手" : "☗ 先手"}</div>
                    {play && demise(bottom)}
                    <div className="hand grid h-[calc((100%-40px)/8*6)] w-fit grid-rows-6 bg-[goldenrod]">
                        {hand(bottom)}
                    </div>
                </div>
            </div>
        </>
    );
}
