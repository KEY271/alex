type Notation = { text: string; description: string };
type Outcome = "先手勝ち" | "後手勝ち" | "千日手" | null;

export type Game = {
    mfen: string;
    startpos: string;
    moves: string[];
    line: number;
    forks: Record<number, { selected: number; choices: [number, string][] }>;
    deletions: { ply: number; side: "b" | "w"; count: number }[];
    notation: Notation[];
    saved_review: Variation | null;
    outcome: Outcome;
    evaluations: {
        static_value: number;
        search_value: number | null;
        analysis_value: number | null;
        comment: string | null;
    }[];
    current: number;
    revision: number;
    legal: string[];
    check: boolean;
    repetition: string | null;
};

type SearchLine = { mfen: string; value: number; pv: string[] };
export type Variation = SearchLine & { notation: Notation[]; outcome: Outcome; positions: string[] };

export type Analysis = SearchLine & {
    comment?: string;
    variations: Variation[];
    depth: number;
    seldepth: number;
    nodes: number;
    nps: number;
    elapsed_ms: number;
    hashfull: number;
};

export class Conflict extends Error {}

async function fetchApi(endpoint: string, body?: object, signal?: AbortSignal) {
    const response = await fetch(
        "/api/" + endpoint,
        body
            ? {
                  method: "POST",
                  signal,
                  headers: { "Content-Type": "application/json" },
                  body: JSON.stringify(body)
              }
            : { cache: "no-store" }
    );
    if (response.status === 409) throw new Conflict(await response.text());
    if (!response.ok) throw new Error((await response.text()) || "サーバーに接続できません。");
    return response;
}

export async function request<T>(endpoint: string, body?: object): Promise<T> {
    return (await fetchApi(endpoint, body)).json();
}

type SearchEvent =
    | { type: "info" | "bestmove"; data: Analysis }
    | { type: "error"; data: { status: number; message: string } };

export async function streamSearch(
    body: { score_kind: "match" | "analysis" | "review"; time: number | null; revision: number; multipv: number },
    signal: AbortSignal,
    onProgress: (info: Analysis, id: number) => void
): Promise<Analysis> {
    const response = await fetchApi("bestmove/stream", body, signal);
    if (!response.body) throw new Error("検討結果を受信できません。");
    const id = Number(response.headers.get("x-search-id"));
    if (!Number.isSafeInteger(id) || id <= 0) {
        await response.body.cancel();
        throw new Error("探索番号を取得できません。サーバーを更新してください。");
    }
    const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
    let pending = "";
    try {
        for (;;) {
            const { done, value } = await reader.read();
            if (done) throw new Error("検討結果の受信が途中で終了しました。");
            const lines = (pending + value).split("\n");
            pending = lines.pop()!;
            for (const line of lines) {
                signal.throwIfAborted();
                let event: SearchEvent;
                try {
                    event = JSON.parse(line);
                } catch {
                    throw new Error("検討結果の形式が不正です。");
                }
                if (event.type === "error") {
                    if (event.data.status === 409) throw new Conflict(event.data.message);
                    throw new Error(event.data.message);
                }
                if (event.type === "bestmove") return event.data;
                onProgress(event.data, id);
            }
        }
    } finally {
        await reader.cancel().catch(() => {});
    }
}
