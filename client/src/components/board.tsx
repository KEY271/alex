import { useState } from "react";
import { Game } from "../utils/connect";
import { PieceType, Position, Side, square, squares } from "../utils/game";
import Dialog from "./Dialog";
import Piece from "./Piece";

type Props = {
    game: Game;
    position: Position;
    play: (move: string) => void;
};

const handPieces = [
    [PieceType.Archer0, "A", "弓"],
    [PieceType.Arrow, "R", "矢"],
    [PieceType.Knight, "N", "騎"],
    [PieceType.General, "G", "将"],
    [PieceType.Heavy, "H", "重"],
    [PieceType.Light, "L", "歩"]
] as const;

function option(move: string) {
    const base = move.replace(/D$/, "");
    let label = base.endsWith("S") ? "射撃" : "移動";
    if (base.length === 3) {
        const arrows = "ABC".indexOf(base[2].toUpperCase());
        label = arrows < 0 ? "打つ" : "矢 " + arrows + " 本";
    }
    return move.endsWith("D") ? "譲位＋" + label : label;
}

export default function Board({ game, position, play }: Props) {
    const [selected, select] = useState("");
    const [choices, setChoices] = useState<string[]>([]);
    const last = squares(game.moves[game.current - 1] ?? "");
    const targets = new Map<string, string[]>();
    for (const move of game.legal) {
        if (!selected || move === "D") continue;
        const base = move.replace(/D$/, "");
        const drop = base.length === 3;
        const source = drop ? base[2].toUpperCase().replace(/[BC]/, "A") : base.slice(0, 2);
        if (source !== selected) continue;
        const dest = drop ? base.slice(0, 2) : base.slice(2, 4);
        targets.set(dest, [...(targets.get(dest) ?? []), move]);
    }

    const board = Array.from({ length: 64 }, (_, i) => {
        const iy = 7 - Math.floor(i / 8);
        const j = iy * 8 + (i % 8);
        const coord = square(j);
        const [pt, side] = position.board[j];
        const options = targets.get(coord);
        const onClick = () => {
            if (options) {
                if (options.length === 1 && !options[0].endsWith("D")) play(options[0]);
                else setChoices(options);
            } else select(side === position.side && selected !== coord ? coord : "");
        };

        const demise = side == Side.None ? 0 : position.demise[side - 1];
        return (
            <div
                key={j}
                data-border={iy == 3 || iy == 5}
                className="box-border border-b-2 border-r-2 border-black bg-[bisque] data-[border=true]:border-b-red-600">
                <button
                    aria-label={coord}
                    onClick={onClick}
                    data-rev={side == Side.White}
                    data-piece={side == position.side || !!options}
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
    const file = [..."ABCDEFGH"].map((v, i) => {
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
                    {8 - i}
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
                    disabled={!n || side !== position.side}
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
    const [isDemiseDialogOpen, setDemiseDialogOpen] = useState(false);
    const demise = (side: Side) => {
        const disabled = side !== position.side || !game.legal.includes("D");
        return (
            <button
                data-rev={side == Side.White}
                disabled={disabled}
                className="border border-black bg-gray-200 p-1 data-[rev=true]:rotate-180
                    hover:[&:not([disabled])]:bg-[lightsalmon]"
                onClick={() => {
                    setDemiseDialogOpen(true);
                }}>
                譲位
            </button>
        );
    };
    return (
        <>
            <Dialog
                text="指し手を選択"
                isOpen={choices.length > 0}
                onClose={() => setChoices([])}
                candidates={[...choices.map((move): [string, string] => [option(move), move]), ["取消", ""]]}
                action={(move) => () => {
                    setChoices([]);
                    if (move) play(move);
                }}
            />
            <Dialog
                text="本当に譲位しますか？"
                isOpen={isDemiseDialogOpen}
                onClose={() => {
                    setDemiseDialogOpen(false);
                }}
                candidates={[
                    ["はい", true],
                    ["いいえ", false]
                ]}
                action={(yes) => () => {
                    setDemiseDialogOpen(false);
                    if (yes) play("D");
                }}
            />
            <div className="board-layout flex w-fit gap-2">
                <div className="flex h-full rotate-180 flex-col justify-end gap-1">
                    <div
                        data-show={position.side == Side.White}
                        className="rotate-180 border border-black bg-blue-700 text-center text-white
                            data-[show=false]:hidden">
                        後手番
                    </div>
                    <div className="rotate-180 border border-black bg-white px-1">☖ 後手</div>
                    {demise(Side.White)}
                    <div className="hand grid h-[calc((100%-40px)/8*6)] w-fit grid-rows-6 bg-[goldenrod]">
                        {hand(Side.White)}
                    </div>
                </div>
                <div className="flex aspect-square h-full flex-col bg-[bisque]">
                    <div className="grid h-5 w-full grid-cols-8 px-5">{file}</div>
                    <div className="flex w-fit flex-grow">
                        <div className="grid h-full w-5 grid-rows-8">{rank}</div>
                        <div
                            className="box-border grid aspect-square h-full flex-grow grid-cols-8 grid-rows-8 border-l-2
                                border-t-2 border-black">
                            {board}
                        </div>
                        <div className="grid h-full w-5 grid-rows-8">{rank}</div>
                    </div>
                    <div className="grid h-5 w-full grid-cols-8 px-5">{file}</div>
                </div>
                <div className="flex h-full flex-col justify-end gap-1">
                    <div
                        data-show={position.side == Side.Black}
                        className="border border-black bg-blue-700 text-center text-white data-[show=false]:hidden">
                        先手番
                    </div>
                    <div className="border border-black bg-white px-1">☗ 先手</div>
                    {demise(Side.Black)}
                    <div className="hand grid h-[calc((100%-40px)/8*6)] w-fit grid-rows-6 bg-[goldenrod]">
                        {hand(Side.Black)}
                    </div>
                </div>
            </div>
        </>
    );
}
