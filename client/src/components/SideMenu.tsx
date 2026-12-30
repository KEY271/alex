import { useEffect, useRef } from "react";
import { Game } from "../utils/connect";

type Props = {
    game: Game;
    seek: (n: number, line?: number) => void;
    busy: boolean;
    analyzing: boolean;
    supportsAnalysis: boolean;
    reviewing: boolean;
    review: () => void;
    playing: boolean;
    flipped: boolean;
    flip: () => void;
    reset: () => void;
    deleteMove?: () => void;
    analyze: () => void;
    match: () => void;
    moveNow?: () => void;
    exportRecord: () => void;
    importRecord: (file: File) => void;
    status: string;
    elapsed: number | null;
    limit: number | null;
};

function Record({ game, seek }: Pick<Props, "game" | "seek">) {
    const { moves, current, line = 0, forks = {} } = game;
    const mainFork = Object.entries(forks).find(([, fork]) => fork.choices[0][0] === 0 && fork.selected !== 0);
    const activeComment = game.evaluations[current].comment;
    const active = useRef<HTMLDivElement>(null);
    useEffect(() => {
        const row = active.current;
        const list = row?.parentElement;
        if (row && list) {
            if (row.offsetTop < list.scrollTop || row.offsetHeight > list.clientHeight) list.scrollTop = row.offsetTop;
            else if (row.offsetTop + row.offsetHeight > list.scrollTop + list.clientHeight)
                list.scrollTop = row.offsetTop + row.offsetHeight - list.clientHeight;
        }
    }, [current, line, activeComment]);
    const controls = [
        ["先頭", 0, "M6 5v14M18 5l-8 7 8 7"],
        ["一手戻る", current - 1, "M15 5l-8 7 8 7"],
        ["一手進む", current + 1, "M9 5l8 7-8 7"],
        ["末尾", moves.length, "M18 5v14M6 5l8 7-8 7"]
    ] as const;
    return (
        <section className="flex min-h-0 min-w-0 flex-1 flex-col gap-1">
            <h2 className="flex items-center justify-between">
                {line ? <span className="text-sm font-bold text-blue-900">分岐 {line}</span> : "棋譜"}
                {mainFork && (
                    <button className="text-sm text-blue-900 underline" onClick={() => seek(Number(mainFork[0]), 0)}>
                        本譜へ
                    </button>
                )}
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
                {["開始局面", ...moves].map((move, i) => {
                    const fork = forks[i];
                    const comment = game.evaluations[i].comment;
                    return (
                        <div key={i} ref={i === current ? active : null} className="flex items-center">
                            <button
                                title={game.notation?.[i - 1]?.description}
                                className="grid min-w-0 flex-1 grid-cols-[2rem_max-content_minmax(0,1fr)] items-center
                                    text-left enabled:hover:bg-[darksalmon] aria-[current=step]:bg-[lightsalmon]"
                                aria-current={i === current ? "step" : undefined}
                                onClick={() => seek(i)}>
                                <small className="text-center">{i}</small>
                                <span className="whitespace-nowrap">{game.notation?.[i - 1]?.text ?? move}</span>
                                {comment && (
                                    <span title={comment} className="mx-2 min-w-0 text-xs text-emerald-950">
                                        {comment.split(/\r?\n/).map((text, index) => (
                                            <span
                                                key={index}
                                                className="block min-h-4 overflow-hidden text-ellipsis whitespace-pre">
                                                {text}
                                            </span>
                                        ))}
                                    </span>
                                )}
                            </button>
                            {fork && (
                                <label
                                    className="relative shrink-0 cursor-pointer bg-blue-100 px-1 text-sm font-medium
                                        text-blue-900 focus-within:ring-2 hover:bg-blue-200">
                                    分岐 ▾
                                    <select
                                        className="absolute inset-0 w-full cursor-pointer opacity-0"
                                        aria-label={i + "手目の分岐"}
                                        value={fork.selected}
                                        onChange={(event) => {
                                            seek(i, Number(event.target.value));
                                            event.target.blur();
                                        }}>
                                        {fork.choices.map(([id, text]) => (
                                            <option key={id} value={id}>
                                                {id ? "分岐 " + id : "本譜"} {text}
                                            </option>
                                        ))}
                                    </select>
                                </label>
                            )}
                        </div>
                    );
                })}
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
    deleteMove,
    analyze,
    match,
    moveNow,
    importRecord,
    exportRecord,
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
                    <div className="grid h-12 grid-cols-2 gap-1 text-sm max-[800px]:h-9">
                        <button className={button} disabled={!deleteMove} onClick={deleteMove}>
                            手を削除
                        </button>
                        <button className={button} disabled={playing || busy} onClick={reset}>
                            リセット
                        </button>
                    </div>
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
                    <button className={button} disabled={busy} onClick={exportRecord}>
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
