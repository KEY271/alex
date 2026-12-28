import { useEffect, useRef } from "react";
import { Game, Analysis } from "../utils/connect";
import { moveName } from "../utils/game";

export type Result = Analysis & { at: number; side: string };
type Props = {
    game: Game;
    seek: (n: number) => void;
    valid: boolean;
    reset: () => void;
    analyze: (play: boolean) => void;
    result: Result | null;
    play: (move: string) => void;
};

function Record({ game, seek }: Pick<Props, "game" | "seek">) {
    const { moves, current } = game;
    const active = useRef<HTMLButtonElement>(null);
    useEffect(() => {
        const row = active.current;
        const list = row?.parentElement;
        if (row && list) {
            if (row.offsetTop < list.scrollTop) list.scrollTop = row.offsetTop;
            if (row.offsetTop + row.offsetHeight > list.scrollTop + list.clientHeight)
                list.scrollTop = row.offsetTop + row.offsetHeight - list.clientHeight;
        }
    }, [current]);
    let black = game.startpos.split(" ")[1] === "b";
    const controls = [
        ["先頭", 0, "M6 5v14M18 5l-8 7 8 7"],
        ["一手戻る", current - 1, "M15 5l-8 7 8 7"],
        ["一手進む", current + 1, "M9 5l8 7-8 7"],
        ["末尾", moves.length, "M18 5v14M6 5l8 7-8 7"]
    ] as const;
    return (
        <section className="flex min-h-0 w-48 flex-1 flex-col gap-1">
            <h2 className="flex items-center justify-between">
                棋譜{" "}
                <small>
                    {current} / {moves.length} 手
                </small>
            </h2>
            <nav className="flex" aria-label="棋譜の移動">
                {controls.map(([title, n, d]) => (
                    <button
                        key={title}
                        className="flex flex-1 justify-center border border-black bg-gray-200 p-1
                            enabled:hover:bg-[lightsalmon] disabled:text-gray-400"
                        title={title}
                        aria-label={title}
                        disabled={n === current || n < 0 || n > moves.length}
                        onClick={() => seek(n)}>
                        <svg
                            viewBox="0 0 24 24"
                            width="19"
                            height="19"
                            stroke="currentColor"
                            strokeWidth="2"
                            fill="none">
                            <path d={d} />
                        </svg>
                    </button>
                ))}
            </nav>
            <div className="rows relative flex-1 overflow-y-auto border border-black bg-white">
                {["", ...moves].map((move, i) => {
                    const side = black ? "先手" : "後手";
                    if (move && move !== "D") black = !black;
                    return (
                        <button
                            key={i}
                            className="grid w-full grid-cols-[2rem_3rem_auto] items-center text-left
                                hover:bg-[darksalmon] aria-[current=step]:bg-[lightsalmon]"
                            ref={i === current ? active : null}
                            aria-current={i === current ? "step" : undefined}
                            onClick={() => seek(i)}>
                            <small className="text-center">{i}</small>
                            <span>{i ? side : ""}</span>
                            <span>{i ? moveName(move) : "開始局面"}</span>
                        </button>
                    );
                })}
            </div>
        </section>
    );
}

export default function SideMenu({ game, seek, valid, reset, analyze, result, play }: Props) {
    const canSearch = valid && game.legal.some((m) => m !== "D");
    const button =
        "h-12 w-24 border border-black bg-gray-200 p-2 enabled:hover:bg-[lightsalmon] disabled:text-gray-400";
    return (
        <aside className="flex h-full gap-2 px-2 max-[800px]:h-52 max-[800px]:px-0">
            <div className="flex flex-col gap-2">
                <button className={button} onClick={reset}>
                    リセット
                </button>
                <button
                    className={button}
                    aria-label="最善手を指す"
                    title="最善手を指す"
                    disabled={!canSearch}
                    onClick={() => (result?.at === game.current ? play(result.mfen) : analyze(true))}>
                    最善手
                </button>
                <button
                    className={button}
                    title="局面を進めずに解析"
                    disabled={!canSearch}
                    onClick={() => analyze(false)}>
                    解析する
                </button>
                {game.repetition ? (
                    <span className="w-24" role="status">{game.repetition}</span>
                ) : (
                    <>
                        {game.check && <span>王手</span>}
                        {!game.legal.length && <span>合法手なし</span>}
                    </>
                )}
            </div>
            <Record game={game} seek={seek} />
        </aside>
    );
}
