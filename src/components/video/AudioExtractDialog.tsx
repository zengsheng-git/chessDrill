import { useEffect, useState } from "react";
import { extractAudio, mergeAudio, pickAudioFiles } from "../../lib/video/api";

const BTN =
  "rounded-md border border-ink-600 bg-ink-800 px-3 py-1.5 text-sm text-ink-200 transition-colors hover:border-gold-500/60 hover:bg-ink-700 hover:text-gold-300 disabled:cursor-not-allowed disabled:opacity-35 disabled:hover:border-ink-600 disabled:hover:bg-ink-800 disabled:hover:text-ink-200";
const INPUT =
  "w-full rounded-lg border border-ink-600 bg-ink-850 px-2 py-1.5 text-xs text-ink-200 outline-none focus:border-gold-500/60";

type Format = "mp3" | "m4a" | "wav";
type Mode = "extract" | "merge";

const FORMATS: { value: Format; label: string; desc: string }[] = [
  { value: "mp3", label: "MP3", desc: "通用性最好，推荐" },
  { value: "m4a", label: "M4A", desc: "体积更小" },
  { value: "wav", label: "WAV", desc: "无损原始音质，体积大" },
];

function basename(p: string): string {
  const i = Math.max(p.lastIndexOf("\\"), p.lastIndexOf("/"));
  return i >= 0 ? p.slice(i + 1) : p;
}

/** 音频工具: 视频转音频(可指定起始秒) / 多段音频合并为一个 */
export default function AudioExtractDialog({ onClose }: { onClose: () => void }) {
  const [mode, setMode] = useState<Mode>("extract");
  const [format, setFormat] = useState<Format>("mp3");
  /** 视频转音频的起始秒(空串 = 从头) */
  const [startSecs, setStartSecs] = useState("");
  /** 视频转音频的结束秒, 按全片时间轴(空串 = 到结尾); 提交时换算为持续时长 */
  const [endSecs, setEndSecs] = useState("");
  /** 合并模式的音频路径列表(可排序/删除) */
  const [files, setFiles] = useState<string[]>([]);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [outPath, setOutPath] = useState("");

  // Esc 关闭(任务进行中也允许关, 后台任务会自行结束)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);

  const move = (i: number, dir: -1 | 1) => {
    const j = i + dir;
    if (j < 0 || j >= files.length) return;
    const next = [...files];
    [next[i], next[j]] = [next[j]!, next[i]!];
    setFiles(next);
  };

  const extract = () => {
    let secs: number | undefined;
    const startTrim = startSecs.trim();
    if (startTrim) {
      secs = Number(startTrim);
      if (!Number.isFinite(secs) || secs < 0) {
        setError("开始时间必须是 ≥ 0 的数字（秒）");
        return;
      }
    }
    let dur: number | undefined;
    const endTrim = endSecs.trim();
    if (endTrim) {
      const end = Number(endTrim);
      if (!Number.isFinite(end) || end < 0) {
        setError("结束时间必须是 ≥ 0 的数字（秒）");
        return;
      }
      if (end <= (secs ?? 0)) {
        setError("结束时间必须大于开始时间");
        return;
      }
      dur = end - (secs ?? 0);
    }
    setError(null);
    setWorking(true);
    extractAudio(format, secs, dur)
      .then((p) => {
        setOutPath(p);
        setStartSecs("");
        setEndSecs("");
      })
      .catch((e) => setError(e instanceof Error ? e.message : String(e)))
      .finally(() => setWorking(false));
  };

  const merge = () => {
    if (files.length < 2) {
      setError("至少需要选择两段音频");
      return;
    }
    setError(null);
    setWorking(true);
    mergeAudio(format, files)
      .then((p) => {
        setOutPath(p);
      })
      .catch((e) => setError(e instanceof Error ? e.message : String(e)))
      .finally(() => setWorking(false));
  };

  const pick = () => {
    setError(null);
    pickAudioFiles()
      .then((picked) => {
        if (picked.length > 0) setFiles((prev) => [...prev, ...picked]);
      })
      .catch((e) => setError(e instanceof Error ? e.message : String(e)));
  };

  const done = !!outPath;

  return (
    <div
      className="fixed inset-0 z-[60] flex items-center justify-center bg-ink-950/70"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        className="flex max-h-[86vh] w-[min(440px,calc(100vw-24px))] flex-col gap-2.5 rounded-xl border border-gold-500/40 bg-ink-900 p-3.5 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex shrink-0 items-center justify-between">
          <span className="text-sm font-bold text-gold-300">音频工具</span>
          <button
            onClick={onClose}
            title="关闭（Esc）"
            className="rounded px-1.5 py-0.5 text-ink-400 transition-colors hover:bg-ink-800 hover:text-ink-200"
          >
            ✕
          </button>
        </div>

        {/* 模式切换 */}
        {!working && !done && (
          <div className="flex shrink-0 gap-1 rounded-lg border border-ink-600 bg-ink-850 p-0.5">
            {(
              [
                ["extract", "视频转音频"],
                ["merge", "音频合并"],
              ] as [Mode, string][]
            ).map(([m, label]) => (
              <button
                key={m}
                onClick={() => {
                  setMode(m);
                  setError(null);
                }}
                className={`flex-1 rounded-md px-2 py-1 text-xs transition-colors ${
                  mode === m
                    ? "bg-gold-500/15 font-medium text-gold-300"
                    : "text-ink-400 hover:text-ink-200"
                }`}
              >
                {label}
              </button>
            ))}
          </div>
        )}

        {error && (
          <div className="shrink-0 rounded-lg border border-verm-600/40 bg-verm-600/10 px-3 py-2 text-xs text-verm-600">
            {error}
          </div>
        )}

        {working ? (
          <div className="py-10 text-center text-sm text-ink-400">
            <span className="animate-pulse">
              {mode === "extract" ? "正在转换，请在弹出窗口选择视频与保存位置…" : "正在合并，请在弹出窗口选择保存位置…"}
            </span>
          </div>
        ) : done ? (
          <div className="flex flex-col gap-2 py-1 text-xs">
            <div className="rounded-lg border border-gold-500/40 bg-gold-500/10 px-2.5 py-2 text-[11px] text-gold-300">
              {mode === "extract" ? "转换完成！" : "合并完成！"}
            </div>
            <div className="break-all rounded-lg border border-ink-600 bg-ink-850 px-2.5 py-2 text-[11px] leading-5 text-ink-300">
              {outPath}
            </div>
          </div>
        ) : (
          <div className="min-h-0 flex-1 overflow-y-auto pr-0.5">
            {mode === "extract" ? (
              <div className="flex flex-col gap-2.5 py-1 text-xs">
                <div className="text-[11px] leading-5 text-ink-400">
                  选择音轨格式后点「选择视频…」，在弹出窗口选定视频与保存位置。
                </div>
                <div className="grid grid-cols-2 gap-2">
                  <label className="flex flex-col gap-1">
                    <span className="text-ink-300">开始时间（秒）</span>
                    <input
                      value={startSecs}
                      onChange={(e) => setStartSecs(e.target.value)}
                      className={INPUT}
                      inputMode="decimal"
                      placeholder="留空 = 从头"
                    />
                  </label>
                  <label className="flex flex-col gap-1">
                    <span className="text-ink-300">结束时间（秒）</span>
                    <input
                      value={endSecs}
                      onChange={(e) => setEndSecs(e.target.value)}
                      className={INPUT}
                      inputMode="decimal"
                      placeholder="留空 = 到结尾"
                    />
                  </label>
                </div>
                <FormatPicker format={format} setFormat={setFormat} />
              </div>
            ) : (
              <div className="flex flex-col gap-2.5 py-1 text-xs">
                <div className="text-[11px] leading-5 text-ink-400">
                  选择两段以上音频（可混选格式），按列表顺序首尾拼接；可用 ↑ ↓ 调整顺序、✕ 移除。
                </div>
                {files.length > 0 && (
                  <div className="flex flex-col gap-1">
                    {files.map((f, i) => (
                      <div
                        key={`${f}:${i}`}
                        className="flex items-center gap-1 rounded-lg border border-ink-600 bg-ink-850 px-2 py-1"
                      >
                        <span className="w-5 shrink-0 text-center text-[10px] text-ink-500">{i + 1}</span>
                        <span className="min-w-0 flex-1 truncate text-[11px] text-ink-200" title={f}>
                          {basename(f)}
                        </span>
                        <button
                          onClick={() => move(i, -1)}
                          disabled={i === 0}
                          title="上移"
                          className="rounded px-1 text-ink-400 hover:text-gold-300 disabled:opacity-25"
                        >
                          ↑
                        </button>
                        <button
                          onClick={() => move(i, 1)}
                          disabled={i === files.length - 1}
                          title="下移"
                          className="rounded px-1 text-ink-400 hover:text-gold-300 disabled:opacity-25"
                        >
                          ↓
                        </button>
                        <button
                          onClick={() => setFiles(files.filter((_, j) => j !== i))}
                          title="移除"
                          className="rounded px-1 text-ink-400 hover:text-verm-400"
                        >
                          ✕
                        </button>
                      </div>
                    ))}
                  </div>
                )}
                <button onClick={pick} className={BTN}>
                  {files.length > 0 ? "继续添加…" : "选择音频文件…"}
                </button>
                <FormatPicker format={format} setFormat={setFormat} />
              </div>
            )}
          </div>
        )}

        <div className="flex shrink-0 gap-2">
          {working ? (
            <button onClick={onClose} className={`${BTN} flex-1`}>
              后台等待（可关闭）
            </button>
          ) : done ? (
            <>
              <button onClick={() => setOutPath("")} className={`${BTN} flex-1`}>
                再来一次
              </button>
              <button
                onClick={onClose}
                className="flex-[2] rounded-lg bg-gold-500 px-4 py-1.5 text-sm font-medium text-white hover:opacity-90"
              >
                完成
              </button>
            </>
          ) : mode === "extract" ? (
            <>
              <button onClick={onClose} className={`${BTN} flex-1`}>
                取消
              </button>
              <button
                onClick={extract}
                className="flex-[2] rounded-lg bg-gold-500 px-4 py-1.5 text-sm font-medium text-white hover:opacity-90"
              >
                选择视频…
              </button>
            </>
          ) : (
            <>
              <button onClick={onClose} className={`${BTN} flex-1`}>
                取消
              </button>
              <button
                onClick={merge}
                disabled={files.length < 2}
                className="flex-[2] rounded-lg bg-gold-500 px-4 py-1.5 text-sm font-medium text-white hover:opacity-90 disabled:cursor-not-allowed disabled:opacity-40"
              >
                开始合并
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

function FormatPicker({ format, setFormat }: { format: Format; setFormat: (f: Format) => void }) {
  return (
    <div className="flex flex-col gap-1.5">
      {FORMATS.map((f) => (
        <label
          key={f.value}
          className={`flex cursor-pointer items-center gap-2 rounded-lg border px-2.5 py-2 transition-colors ${
            format === f.value
              ? "border-gold-500/60 bg-gold-500/10"
              : "border-ink-600 bg-ink-850 hover:border-ink-500"
          }`}
        >
          <input
            type="radio"
            name="audio-format"
            checked={format === f.value}
            onChange={() => setFormat(f.value)}
            className="accent-gold-500"
          />
          <span className="w-10 font-medium text-ink-100">{f.label}</span>
          <span className="text-[11px] text-ink-400">{f.desc}</span>
        </label>
      ))}
    </div>
  );
}
