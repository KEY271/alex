import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useDispatch } from "react-redux";
import EvaluationGraph from "./components/EvaluationGraph";
import Board from "./components/board";
import ReplayDialog, { Replay } from "./components/ReplayDialog";
import SettingsDialog, { AnalysisSettings, MatchSettings, ReviewSettings, Settings } from "./components/SettingsDialog";
import SideMenu from "./components/SideMenu";
import { Allotment } from "allotment";
import "allotment/dist/style.css";
import { Position, Side, sideName } from "./utils/game";
import { Analysis, Conflict, Game, request, streamSearch } from "./utils/connect";
import { received, searched } from "./utils/slices/position";
import { useSelector } from "./utils/store";

type ActiveSearch = {
    controller: AbortController;
    id?: number;
    stopping?: boolean;
    takeBack?: () => Promise<void>;
};
type Result = Analysis & { at: number; side: string; final: boolean };

function App() {
    const game = useSelector((state) => state.position);
    const dispatch = useDispatch();
    const locked = useRef(false);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState("");
    const [analysisSettings, setAnalysisSettings] = useState<AnalysisSettings>({
        mode: "analysis",
        time: 3,
        multipv: 3
    });
    const [matchSettings, setMatchSettings] = useState<MatchSettings>({
        mode: "match",
        time: 3,
        black: "人",
        white: "Alex"
    });
    const [reviewSettings, setReviewSettings] = useState<ReviewSettings>({ mode: "review", time: 3, multipv: 1 });
    const [reviewing, setReviewing] = useState(false);
    const reviewStopped = useRef(false);
    const [dialog, setDialog] = useState<Settings | null>(null);
    const [elapsed, setElapsed] = useState<number | null>(null);
    const [result, setResult] = useState<Result | null>(null);
    // Keep the selected line stable as deeper iterations replace the results.
    const [replay, setReplay] = useState<Replay | null>(null);
    const [playing, setPlaying] = useState(false);
    const { black, white } = matchSettings;
    const [boardFlipped, setBoardFlipped] = useState(false);
    const [matchFlipped, setMatchFlipped] = useState(false);
    const flipped = playing ? matchFlipped : boardFlipped;
    const search = useRef<ActiveSearch | null>(null);
    const searching = elapsed !== null;
    const [analyzing, setAnalyzing] = useState(false);
    const analysisTask = useRef<Promise<void> | null>(null);
    const analyzedRevision = useRef<number | null>(null);
    const limit = playing ? matchSettings.time : reviewing ? reviewSettings.time : analysisSettings.time;
    const mfen = game?.mfen;
    const position = useMemo(() => (mfen ? new Position(mfen) : null), [mfen]);
    const side = position?.side ?? Side.None;
    const player = side === Side.Black ? black : white;
    const automatic = playing && player === "Alex";

    const handleError = useCallback(
        async (e: unknown) => {
            setAnalyzing(false);
            setPlaying(false);
            if (e instanceof DOMException && e.name === "AbortError") return;
            setError(e instanceof Error && !(e instanceof TypeError) ? e.message : "サーバーに接続できません。");
            if (e instanceof Conflict) {
                setResult(null);
                try {
                    dispatch(received(await request<Game>("game")));
                } catch {
                    setError("局面の再取得に失敗しました。");
                }
            }
        },
        [dispatch]
    );

    const run = useCallback(
        async (task: () => Promise<void>) => {
            if (locked.current) return;
            locked.current = true;
            setBusy(true);
            setError("");
            try {
                await task();
            } catch (e) {
                await handleError(e);
            } finally {
                locked.current = false;
                setBusy(false);
            }
        },
        [handleError]
    );

    const refresh = useCallback(
        () =>
            run(async () => {
                const next = await request<Game>("game");
                setResult(null);
                dispatch(received(next));
            }),
        [run, dispatch]
    );
    useEffect(() => {
        void refresh();
    }, [refresh]);

    const stopSearch = useCallback(async () => {
        const active = search.current;
        if (!active || active.stopping) return;
        // Until the first completed iteration there is no result to finalize.
        if (!active.id) {
            active.controller.abort();
            return;
        }
        active.stopping = true;
        try {
            await request<boolean>("bestmove/stop", { id: active.id });
        } catch {
            if (search.current === active) {
                active.controller.abort();
                setError("探索の中止を確認できなかったため、通信を切断しました。");
            }
        }
    }, []);

    const finishAnalysis = useCallback(async () => {
        const task = analysisTask.current;
        if (!task) return;
        // The foreground action now owns completion and error handling.
        analysisTask.current = null;
        await stopSearch();
        await task;
    }, [stopSearch]);

    const change = useCallback(
        async (endpoint: string, body: object, analysis: Result | null = null) => {
            await finishAnalysis();
            const next = await request<Game>(endpoint, { ...body, revision: game?.revision });
            dispatch(received(next));
            setResult(analysis);
        },
        [dispatch, game, finishAnalysis]
    );
    const seek = useCallback(
        (n: number, line?: number) => {
            if (!playing && game && n >= 0 && (line !== undefined || (n <= game.moves.length && n !== game.current)))
                void run(() => change("current", { current: n, line }));
        },
        [game, change, run, playing]
    );
    const commitMove = useCallback(
        async (move: string, analysis: Result | null) => {
            if (!game) return;
            if (!game.forks && game.current < game.moves.length)
                throw new Error("分岐を作成するにはサーバーを更新してください。");
            await change("move", { mfen: move }, analysis);
        },
        [game, change]
    );

    useEffect(() => {
        if (!game || playing) return;
        const handle = (e: KeyboardEvent) => {
            if (
                e.target instanceof HTMLInputElement ||
                e.target instanceof HTMLSelectElement ||
                document.querySelector("dialog[open]") ||
                e.metaKey ||
                e.altKey ||
                e.ctrlKey
            )
                return;
            const keys: Record<string, number> = {
                ArrowLeft: game.current - 1,
                ArrowRight: game.current + 1,
                Home: 0,
                End: game.moves.length
            };
            if (e.key in keys) {
                e.preventDefault();
                seek(keys[e.key]);
            }
        };
        window.addEventListener("keydown", handle);
        return () => window.removeEventListener("keydown", handle);
    }, [game, seek, playing]);
    const turn = sideName(side);
    const analyze = useCallback(
        async (settings: Settings, snapshot: Game) => {
            const side = new Position(snapshot.mfen).side;
            const turn = sideName(side);
            const kind = settings.mode;
            const controller = new AbortController();
            const active: ActiveSearch = { controller };
            search.current = active;
            const start = performance.now();
            setError("");
            setResult(null);
            setElapsed(0);
            const timer = window.setInterval(() => setElapsed((performance.now() - start) / 1000), 100);
            let data: Analysis;
            try {
                data = await streamSearch(
                    {
                        time: settings.time,
                        revision: snapshot.revision,
                        score_kind: kind,
                        multipv: settings.mode === "match" ? 1 : settings.multipv
                    },
                    controller.signal,
                    (info, id) => {
                        active.id = id;
                        setResult({ ...info, at: snapshot.current, side: turn, final: false });
                    }
                );
            } catch (error) {
                setResult(null);
                if (controller.signal.aborted) return active.takeBack?.();
                throw error;
            } finally {
                search.current = null;
                clearInterval(timer);
                setElapsed(null);
            }
            if (controller.signal.aborted) return active.takeBack?.();
            if (data.mfen === "resign") {
                const message = "最善手が得られませんでした。時間の上限を延ばしてください。";
                if (settings.mode === "match") throw new Error(message);
                setError(message);
                return;
            }
            const analysis = { ...data, at: snapshot.current, side: turn, final: true };
            dispatch(searched({ kind, comment: data.comment, value: side === Side.Black ? data.value : -data.value }));
            setResult(analysis);
            if (settings.mode === "match") await commitMove(data.mfen, analysis);
        },
        [dispatch, commitMove]
    );

    // Saving a score changes the Redux snapshot, but only a new position
    // or a new session should start another search.
    useEffect(() => {
        if (!analyzing) {
            analyzedRevision.current = null;
            return;
        }
        if (busy || !game || analyzedRevision.current === game.revision || !game.legal.some((m) => m !== "D")) return;
        analyzedRevision.current = game.revision;
        const task = analyze(analysisSettings, game);
        analysisTask.current = task;
        void task
            .catch((error) => {
                if (analysisTask.current === task) return handleError(error);
            })
            .finally(() => {
                if (analysisTask.current === task) analysisTask.current = null;
            });
    }, [analyzing, busy, game, analyze, analysisSettings, handleError]);

    useEffect(() => {
        if (!playing || busy || !game) return;
        if (!game.legal.length) setPlaying(false);
        else if (automatic) {
            if (game.legal.length === 1 && game.legal[0] === "D") void run(() => commitMove("D", null));
            else void run(() => analyze(matchSettings, game));
        }
    }, [playing, busy, game, automatic, run, commitMove, analyze, matchSettings]);

    if (!game || !position)
        return (
            <main className="loading">
                {error || "局面を取得中…"}
                {error && (
                    <button disabled={busy} onClick={refresh}>
                        再接続
                    </button>
                )}
            </main>
        );
    const supportsAnalysis = "comment" in game.evaluations[0];
    const deletion = game.deletions?.find(({ side }) => !playing || (side === "b" ? black : white) === "人");
    const deleteMove = () => {
        if (!deletion) return;
        const { ply, count } = deletion;
        const extra = count - (game.moves.length - ply + 1);
        const detail = extra ? "（別の分岐の " + extra + " 手を含む）" : "";
        if (count > 1 && !window.confirm(ply + " 手目から先の " + count + " 手" + detail + "を削除しますか？")) return;
        const remove = () => change("delete", { ply, count });
        if (automatic && search.current) {
            // The match search owns the foreground lock until it unwinds.
            search.current.takeBack = remove;
            search.current.controller.abort();
        } else {
            void run(remove);
        }
    };
    const reset = () => {
        if (window.confirm("棋譜を消去して初期局面に戻しますか？")) void run(() => change("board", {}));
    };
    const exportRecord = () =>
        run(async () => {
            const record = await request("record?revision=" + game.revision);
            const json = JSON.stringify(record, null, 2);
            const url = URL.createObjectURL(new Blob([json], { type: "application/json" }));
            const link = document.createElement("a");
            link.href = url;
            link.download = "alex-" + new Date().toISOString().slice(0, 19).replace(/:/g, "-") + "Z.json";
            link.click();
            setTimeout(() => URL.revokeObjectURL(url), 1000);
        });
    const importRecord = (file: File) =>
        run(async () => {
            let record: unknown;
            try {
                record = JSON.parse(await file.text());
            } catch {
                throw new Error("棋譜を読み込めません。JSON ファイルを選択してください。");
            }
            if (window.confirm("現在の棋譜を「" + file.name + "」の内容で置き換えますか？"))
                await change("game", { record });
        });

    const reviewRecord = (settings: ReviewSettings) =>
        run(async () => {
            setReviewSettings(settings);
            reviewStopped.current = false;
            setReviewing(true);
            try {
                let snapshot = game;
                for (let current = 0; current <= game.moves.length && !reviewStopped.current; current++) {
                    if (snapshot.current !== current) {
                        snapshot = await request<Game>("current", { current, revision: snapshot.revision });
                        dispatch(received(snapshot));
                        setResult(null);
                    }
                    if (!reviewStopped.current && snapshot.legal.some((move) => move !== "D"))
                        await analyze(settings, snapshot);
                }
            } finally {
                setReviewing(false);
            }
        });
    const analysisStatus = searching ? "検討中" : "検討モード（探索停止中）";
    const saved = !playing && !searching && !result && !error ? game.saved_review : null;
    const variations = result?.variations ?? (saved ? [saved] : []);
    const resultPly = result?.at ?? game.current;
    const showArrows =
        !playing &&
        (!busy || reviewing) &&
        (saved || (result?.at === game.current && (result.final || (elapsed ?? 0) >= 0.2)));
    const outcome = game.outcome ?? game.repetition ?? (!game.legal.length ? "合法手なし" : null);
    return (
        <main className="flex h-full flex-col">
            {!supportsAnalysis && (
                <p className="bg-amber-100 px-3 py-1 text-sm">
                    評価値と解析コメントを保存するには、棋譜をエクスポートしてからサーバーを更新し、再読み込みしてください。
                </p>
            )}
            {(!game.notation || result?.variations.some((line) => !line.positions)) && (
                <p className="bg-amber-100 px-3 py-1 text-sm">
                    読み筋再生を使うには、必要な棋譜をエクスポートしてからサーバーを更新し、再読み込みしてください。
                </p>
            )}
            {replay && <ReplayDialog {...replay} onClose={() => setReplay(null)} />}
            {dialog && (
                <SettingsDialog
                    initial={dialog}
                    onCancel={() => setDialog(null)}
                    onStart={(settings) => {
                        setDialog(null);
                        setError("");
                        setResult(null);
                        if (settings.mode === "match") {
                            setMatchSettings(settings);
                            setMatchFlipped(
                                settings.black === settings.white ? boardFlipped : settings.black === "Alex"
                            );
                            setPlaying(true);
                        } else if (settings.mode === "review") {
                            void reviewRecord(settings);
                        } else {
                            setAnalysisSettings(settings);
                            setAnalyzing(true);
                        }
                    }}
                />
            )}
            <div className="min-h-0 min-w-0 flex-1">
                <Allotment vertical defaultSizes={[3, 1]}>
                    <div className="flex h-full gap-y-2 overflow-auto p-2 max-[800px]:flex-col">
                        <Board
                            disabled={busy || automatic || !!outcome}
                            key={game.revision + "-" + playing}
                            game={game}
                            position={position}
                            variations={showArrows ? variations : undefined}
                            play={(move) => run(() => commitMove(move, null))}
                            flipped={flipped}
                        />
                        <SideMenu
                            playing={playing}
                            flipped={flipped}
                            flip={() => (playing ? setMatchFlipped : setBoardFlipped)(!flipped)}
                            game={game}
                            seek={seek}
                            busy={busy}
                            analyzing={analyzing}
                            supportsAnalysis={supportsAnalysis}
                            reviewing={reviewing}
                            review={() => {
                                if (!reviewing) return setDialog(reviewSettings);
                                reviewStopped.current = true;
                                void stopSearch();
                            }}
                            reset={reset}
                            deleteMove={deletion && (!busy || (automatic && searching)) ? deleteMove : undefined}
                            importRecord={importRecord}
                            exportRecord={exportRecord}
                            status={
                                reviewing
                                    ? "解析中（" + game.current + " / " + game.moves.length + " 手）"
                                    : outcome ||
                                      (playing
                                          ? turn + "番（" + player + "）"
                                          : analyzing
                                            ? analysisStatus
                                            : "自由操作")
                            }
                            elapsed={elapsed}
                            limit={limit}
                            match={() => {
                                if (!playing) return setDialog(matchSettings);
                                search.current?.controller.abort();
                                setError("");
                                setResult(null);
                                setPlaying(false);
                                setElapsed(null);
                            }}
                            moveNow={result ? stopSearch : undefined}
                            analyze={() => {
                                if (!analyzing) return setDialog(analysisSettings);
                                void run(async () => {
                                    await finishAnalysis();
                                    setAnalyzing(false);
                                });
                            }}
                        />
                    </div>
                    <div
                        className="grid h-full grid-cols-2 gap-3 overflow-auto bg-white p-2 max-[800px]:grid-cols-1
                            max-[800px]:grid-rows-[9rem_auto]">
                        <EvaluationGraph game={game} seek={seek} disabled={playing || busy} />
                        <div className="min-h-24 min-w-0 overflow-auto">
                            <div
                                className="h-full w-full overflow-y-auto border border-slate-300 p-1"
                                aria-live="polite">
                                {error && (
                                    <div role="alert">
                                        {error}{" "}
                                        <button className="border border-black bg-gray-200 px-2" onClick={refresh}>
                                            再取得
                                        </button>
                                    </div>
                                )}

                                {searching && !result && "探索中…"}
                                {!result &&
                                    !saved &&
                                    !error &&
                                    !searching &&
                                    (playing
                                        ? turn + "の手を待っています。"
                                        : analyzing
                                          ? outcome || "指し手を選んでください。"
                                          : "「検討」で現在の局面の評価値と読み筋を表示します。")}
                                {(result || saved) && (
                                    <>
                                        <div>
                                            {resultPly ? resultPly + " 手目の局面" : "開始局面"} ・{" "}
                                            {result?.side ?? "先手"}視点
                                            {saved && (
                                                <span className="ml-2 text-sm text-emerald-800">保存済みの解析</span>
                                            )}
                                        </div>
                                        {result && (
                                            <div
                                                className="flex flex-wrap gap-x-4 bg-slate-50 px-2 py-1 text-sm
                                                    tabular-nums">
                                                {searching && <span className="text-blue-800">途中経過</span>}
                                                <span title="完了した深さ / 静止探索を含むその反復の最大手数">
                                                    深さ {result.depth} / {result.seldepth}
                                                </span>
                                                <span>探索時間 {(result.elapsed_ms / 1000).toFixed(2)} 秒</span>
                                                <span>探索局面数 {result.nodes.toLocaleString("ja-JP")}</span>
                                                <span title="1秒あたりの探索局面数">
                                                    NPS {result.nps.toLocaleString("ja-JP")}
                                                </span>
                                                <span>ハッシュ使用率 {(result.hashfull / 10).toFixed(1)}%</span>
                                            </div>
                                        )}
                                        <ol className="divide-y divide-slate-200 text-sm">
                                            {variations.map((line, index) => (
                                                <li key={line.mfen}>
                                                    <button
                                                        type="button"
                                                        disabled={!line.positions}
                                                        aria-haspopup="dialog"
                                                        onClick={() => setReplay({ line, rank: index + 1, flipped })}
                                                        className="flex w-full items-baseline gap-2 px-2 py-1 text-left
                                                            enabled:hover:bg-blue-50">
                                                        <span className="text-slate-500">{index + 1}位</span>
                                                        <strong
                                                            className="min-w-14 text-right tabular-nums"
                                                            aria-label={"評価値 " + line.value}>
                                                            {line.value > 0 ? "+" : ""}
                                                            {line.value}
                                                        </strong>
                                                        <span className="min-w-0 flex-1">
                                                            {line.notation?.map((move, i) => (
                                                                <span
                                                                    key={i}
                                                                    title={move.description}
                                                                    className="inline-block whitespace-nowrap
                                                                        first:font-bold">
                                                                    {move.text}
                                                                    {"\u00a0"}
                                                                </span>
                                                            )) ?? [line.mfen, ...line.pv].join(" ")}
                                                            {line.outcome && (
                                                                <span className="whitespace-nowrap">
                                                                    {line.outcome}
                                                                </span>
                                                            )}
                                                        </span>
                                                        {line.positions && (
                                                            <span className="shrink-0 font-medium text-blue-800">
                                                                ▶ 再生
                                                            </span>
                                                        )}
                                                    </button>
                                                </li>
                                            ))}
                                        </ol>
                                    </>
                                )}
                            </div>
                        </div>
                    </div>
                </Allotment>
            </div>
        </main>
    );
}
export default App;
