import { useEffect, useRef } from "react";
import { Game } from "../utils/connect";

type Props = {
    game: Game;
    seek: (n: number) => void;
    busy: boolean;
    analyzing: boolean;
    supportsAnalysis: boolean;
    reviewing: boolean;
    review: () => void;
    playing: boolean;
    flipped: boolean;
    flip: () => void;
    reset: () => void;
    analyze: () => void;
    match: () => void;
    moveNow?: () => void;
    importRecord: (file: File) => void;
    status: string;
    elapsed: number | null;
    limit: number | null;
};

function exportRecord({ startpos, moves, evaluations }: Game) {
    const search_values = evaluations.map((score) => score.search_value);
    const analysis_values = evaluations.map((score) => score.analysis_value);
    const comments = evaluations.some((e) => e.comment) ? evaluations.map((e) => e.comment) : undefined;
    const json = JSON.stringify({ startpos, moves, search_values, analysis_values, comments }, null, 2);
    const url = URL.createObjectURL(new Blob([json], { type: "application/json" }));
    const link = document.createElement("a");
    link.href = url;
    link.download = "alex-" + new Date().toISOString().slice(0, 19).replace(/:/g, "-") + "Z.json";
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function Record({ game, seek }: Pick<Props, "game" | "seek">) {
    const { moves, current } = game;
    const active = useRef<HTMLButtonElement>(null);
    useEffect(() => {
        const row = active.current;
        const list = row?.parentElement;
        if (row && list) {
            if (row.offsetTop < list.scrollTop || row.offsetHeight > list.clientHeight) list.scrollTop = row.offsetTop;
            else if (row.offsetTop + row.offsetHeight > list.scrollTop + list.clientHeight)
                list.scrollTop = row.offsetTop + row.offsetHeight - list.clientHeight;
        }
    }, [current]);
    const controls = [
        ["先頭", 0, "M6 5v14M18 5l-8 7 8 7"],
        ["一手戻る", current - 1, "M15 5l-8 7 8 7"],
        ["一手進む", current + 1, "M9 5l8 7-8 7"],
        ["末尾", moves.length, "M18 5v14M6 5l8 7-8 7"]
    ] as const;
    return (
        <section className="flex min-h-0 min-w-0 flex-1 flex-col gap-1">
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
                {["開始局面", ...moves].map((move, i) => (
                    <button
                        key={i}
                        title={game.notation?.[i - 1]?.description}
                        className="grid w-full grid-cols-[2rem_max-content_minmax(0,1fr)] items-center text-left
                            enabled:hover:bg-[darksalmon] aria-[current=step]:bg-[lightsalmon]"
                        ref={i === current ? active : null}
                        aria-current={i === current ? "step" : undefined}
                        onClick={() => seek(i)}>
                        <small className="text-center">{i}</small>
                        <span className="whitespace-nowrap">{game.notation?.[i - 1]?.text ?? move}</span>
                        {game.evaluations[i].comment && (
                            <span
                                title={game.evaluations[i].comment ?? undefined}
                                className="mx-2 truncate text-xs text-emerald-950">
                                {game.evaluations[i].comment}
                            </span>
                        )}
                    </button>
                ))}
            </div>
        </section>
    );
}

export default function SideMenu({
    game,
    seek,
    busy,
    analyzing,
    supportsAnalysis,
    reviewing,
    review,
    playing,
    flipped,
    flip,
    reset,
    analyze,
    match,
    moveNow,
    importRecord,
    status,
    elapsed,
    limit
}: Props) {
    const recordFile = useRef<HTMLInputElement>(null);
    const searching = elapsed !== null;
    const canSearch = game.legal.some((m) => m !== "D");
    const button = "border border-black bg-gray-200 enabled:hover:bg-[lightsalmon] disabled:text-gray-400";
    const stop = "border border-red-800 bg-red-700 text-white enabled:hover:bg-red-800 disabled:opacity-60";
    return (
        <aside
            className="flex h-full min-w-0 flex-1 flex-col gap-2 pl-2 max-[800px]:h-[19rem] max-[800px]:flex-none
                max-[800px]:pl-0">
            <div
                className="flex flex-wrap items-baseline justify-between gap-x-1 text-sm"
                title={game.repetition ?? (game.outcome ? (game.check ? "詰み" : "合法手なし") : undefined)}>
                <span role="status" className="font-bold">
                    {status}
                    {game.check && !game.outcome && "・王手"}
                </span>
                {searching && (
                    <span className="tabular-nums">
                        経過 {elapsed.toFixed(1)} 秒（{limit === null ? "上限なし" : "上限 " + limit + " 秒"}）
                    </span>
                )}
            </div>
            <div className="grid min-h-0 flex-1 grid-cols-[9rem_minmax(0,1fr)] gap-2">
                <div
                    className="flex flex-col gap-2 text-[17px] max-[800px]:gap-1 max-[800px]:text-base [&>button]:h-12
                        max-[800px]:[&>button]:h-9">
                    <button
                        className={
                            playing
                                ? stop
                                : `border border-blue-900 bg-blue-800 text-white enabled:hover:bg-blue-900
                                    disabled:bg-slate-400`
                        }
                        disabled={playing ? busy && !searching : busy || analyzing || !canSearch}
                        onClick={match}>
                        {playing ? "対局中断" : "対局開始"}
                    </button>
                    {playing && searching ? (
                        <button className={button} disabled={!moveNow} onClick={moveNow}>
                            今すぐ指す
                        </button>
                    ) : (
                        <button
                            className={analyzing ? stop : button}
                            disabled={!supportsAnalysis || playing || busy || (!analyzing && !canSearch)}
                            onClick={analyze}>
                            {analyzing ? "検討終了" : "検討"}
                        </button>
                    )}
                    <button
                        className={reviewing ? stop : button}
                        disabled={
                            !supportsAnalysis ||
                            (!reviewing && (playing || busy || analyzing || (!game.moves.length && !canSearch)))
                        }
                        onClick={review}>
                        {reviewing ? "解析中止" : "解析"}
                    </button>
                    <button className={button} aria-pressed={flipped} onClick={flip}>
                        盤面反転
                    </button>
                    <button className={button} disabled={playing || busy} onClick={reset}>
                        リセット
                    </button>
                    <input
                        hidden
                        ref={recordFile}
                        type="file"
                        accept=".json,application/json"
                        onChange={(event) => {
                            const file = event.target.files?.[0];
                            event.target.value = "";
                            if (file) void importRecord(file);
                        }}
                    />
                    <button className={button} disabled={playing || busy} onClick={() => recordFile.current?.click()}>
                        棋譜インポート
                    </button>
                    <button className={button} onClick={() => exportRecord(game)}>
                        棋譜エクスポート
                    </button>
                </div>
                <fieldset disabled={playing || busy} className="flex min-h-0 min-w-0">
                    <Record game={game} seek={seek} />
                </fieldset>
            </div>
        </aside>
    );
}
