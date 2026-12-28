import { useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { useEffect } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";

type Match = { seg: number; loc: string; snippet: [string, boolean][] };
type Hit = { id: number; name: string; path: string; size: number; mtime: number; fuzzy: boolean; score: number; terms: string[]; matches: Match[] };
type Report = { indexed: number; unchanged: number; name_only: number; removed: number; errors: number };

const css = `:root{color-scheme:light;--bg:#f4f6fa;--card:#fff;--fg:#1c2430;--mut:#667085;--line:#e1e6ee;--acc:#1f5fbf;--soft:#e3edfc}
@media(prefers-color-scheme:dark){:root:not([data-theme=light]){color-scheme:dark;--bg:#12151b;--card:#1b2029;--fg:#e8ebf1;--mut:#98a2b3;--line:#2c3442;--acc:#5b9bf5;--soft:#1f2f4a}}
:root[data-theme=dark]{color-scheme:dark;--bg:#12151b;--card:#1b2029;--fg:#e8ebf1;--mut:#98a2b3;--line:#2c3442;--acc:#5b9bf5;--soft:#1f2f4a}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--fg);font:14px/1.5 "Segoe UI",sans-serif}
.app{display:grid;grid-template-columns:190px minmax(0,1fr);grid-template-rows:100vh}
aside{background:var(--card);border-right:1px solid var(--line);padding:16px 10px;display:flex;flex-direction:column;gap:4px}
aside h1{font-size:22px;color:var(--acc);margin:0 8px 14px}main{display:flex;flex-direction:column;min-height:0;padding:14px 16px;gap:8px}
.page{overflow:auto;flex:1}
button,input,select,textarea{font:inherit;color:inherit;background:var(--card);border:1px solid var(--line);border-radius:8px;padding:7px 12px}
button{cursor:pointer}button:hover:enabled{border-color:var(--acc)}button:disabled{opacity:.5}
.primary{background:var(--acc);border-color:var(--acc);color:#fff}
aside button{text-align:left;border-color:transparent}aside button[aria-pressed=true]{background:var(--soft);color:var(--acc);font-weight:600}
.bar{display:flex;gap:8px;flex-wrap:wrap;align-items:center}.bar .q{flex:1;font-size:17px;min-width:200px}textarea{width:100%}
.split{flex:1;min-height:0;display:grid;grid-template-columns:minmax(0,1fr) minmax(300px,42%);gap:12px}
.split>div{overflow:auto;min-height:0}
.status{color:var(--mut);overflow-wrap:anywhere;margin:0;max-height:42px;overflow:auto;font-size:12px}ul{padding:0;margin:0}
li{list-style:none;background:var(--card);border:1px solid var(--line);border-radius:10px;padding:10px 14px;margin-bottom:8px}
li.on{border-color:var(--acc);background:var(--soft)}.hit{cursor:pointer}
.view{background:var(--card);border:1px solid var(--line);border-radius:10px;padding:14px}.view .head{position:sticky;top:-14px;background:var(--card);padding:8px 0;border-bottom:1px solid var(--line)}
.cur{outline:2px solid var(--acc);border-radius:4px}
small{display:block;color:var(--mut);overflow-wrap:anywhere}pre{white-space:pre-wrap;overflow-wrap:anywhere;font:inherit;margin:2px 0 10px}p{margin:4px 0}mark{background:#ffe08a;color:#1c2430;border-radius:3px}
.form{max-width:640px;display:flex;flex-direction:column;gap:8px}.form h3{margin:12px 0 0}.form .primary{align-self:flex-start}`;

const saved = (k: string, d: string) => { try { return localStorage.getItem(k) ?? d; } catch { return d; } };
const keep = (k: string, v: string) => { try { localStorage.setItem(k, v); } catch { /* bỏ qua */ } };
const SIZES: Record<string, [number, number]> = { "": [0, 0], small: [0, 1 << 20], mid: [1 << 20, 10 << 20], big: [10 << 20, 0] };
const kb = (n: number) => n < 1 << 20 ? `${Math.max(1, Math.round(n / 1024))} KB` : `${(n / (1 << 20)).toFixed(1)} MB`;

type Settings = { ocr: boolean; tesseract: string; rescan_minutes: number; tray: boolean; exclude: string; model: string; prompt: string };

function SettingsPage() {
  const [s, setS] = useState<Settings | null>(null);
  const [key, setKey] = useState("");
  const [hasKey, setHasKey] = useState(false);
  const [note, setNote] = useState("");
  const [auto, setAuto] = useState(false);
  useEffect(() => {
    invoke<boolean>("get_autostart").then(setAuto);
    invoke<Settings>("get_settings").then(setS).catch(e => setNote(String(e)));
    invoke<boolean>("gemini_has_key").then(setHasKey);
  }, []);
  if (!s) return <p role="status">{note || "Đang tải…"}</p>;
  const set = (patch: Partial<Settings>) => setS({ ...s, ...patch });
  const save = () => invoke("save_settings", { settings: s })
    .then(() => { setNote("Đã lưu. Bấm Quét lại ở Nguồn dữ liệu để áp dụng cho file cũ."); window.dispatchEvent(new CustomEvent("settings", { detail: s })); })
    .catch(e => setNote(String(e)));
  const storeKey = (value: string) => invoke("gemini_set_key", { key: value })
    .then(() => { setKey(""); setHasKey(!!value); setNote(value ? "Đã lưu key vào Windows Credential Manager." : "Đã xóa key."); })
    .catch(e => setNote(String(e)));
  return <div className="form">
    <h3>Đọc chữ trong PDF scan và ảnh (OCR)</h3>
    <label><input type="checkbox" checked={s.ocr} onChange={e => set({ ocr: e.target.checked })} /> Bật OCR (quét sẽ chậm hơn nhiều)</label>
    <small>Bộ đọc chữ tiếng Việt và Anh đã có sẵn trong ứng dụng.</small>
    <h3>Chạy nền</h3>
    <label><input type="checkbox" checked={s.tray} onChange={e => set({ tray: e.target.checked })} /> Đóng cửa sổ thì chạy ngầm ở khay hệ thống</label>
    <label><input type="checkbox" checked={auto} onChange={e => invoke("set_autostart", { on: e.target.checked }).then(() => setAuto(!auto)).catch(x => setNote(String(x)))} /> Chạy khi mở máy</label>
    <small>Tìm nhanh: Ctrl + Shift + Space, hoặc bấm biểu tượng ở khay.</small>
    <h3>Quét</h3>
    <label>Tự quét lại mỗi <select value={s.rescan_minutes} onChange={e => set({ rescan_minutes: Number(e.target.value) })}>
      <option value={0}>Không tự quét</option><option value={5}>5 phút</option><option value={15}>15 phút</option><option value={60}>1 giờ</option><option value={240}>4 giờ</option></select> (khi ứng dụng đang mở)</label>
    <label>Bỏ qua thư mục (mỗi dòng một tên hoặc đường dẫn đầy đủ)<textarea rows={3} value={s.exclude} onChange={e => set({ exclude: e.target.value })} /></label>
    <h3>Gemini (tùy chọn, cần mạng)</h3>
    <div className="bar"><input className="q" type="password" autoComplete="off" aria-label="Gemini API key" placeholder={hasKey ? "Đã có key. Nhập để thay" : "Dán API key"} value={key} onChange={e => setKey(e.target.value)} />
      <button disabled={!key.trim()} onClick={() => storeKey(key)}>Lưu key</button>{hasKey && <button onClick={() => storeKey("")}>Xóa key</button>}</div>
    <label>Model <input value={s.model} onChange={e => set({ model: e.target.value })} /></label>
    <label>Prompt chuẩn<textarea rows={5} value={s.prompt} onChange={e => set({ prompt: e.target.value })} /></label>
    <button className="primary" onClick={save}>Lưu cài đặt</button>
    <p role="status">{note}</p>
  </div>;
}

function Quick() {
  const [q, setQ] = useState("");
  const [hits, setHits] = useState<Hit[]>([]);
  const [at, setAt] = useState(0);
  useEffect(() => {
    document.documentElement.dataset.theme = saved("theme", "system");
    let stale = false;
    const t = setTimeout(() => invoke<Hit[]>("search", { query: q, options: {}, keep: false })
      .then(h => { if (!stale) { setHits(h.slice(0, 8)); setAt(0); } }), 200);
    return () => { stale = true; clearTimeout(t); };
  }, [q]);
  const openHit = (h?: Hit) => h && invoke("open_file", { id: h.id }).catch(() => invoke("reveal", { path: h.path }))
    .then(() => getCurrentWindow().hide());
  return <div style={{ padding: 12 }} onKeyDown={e => {
    if (e.key === "Escape") getCurrentWindow().hide();
    if (e.key === "ArrowDown") setAt(Math.min(at + 1, hits.length - 1));
    if (e.key === "ArrowUp") setAt(Math.max(at - 1, 0));
    if (e.key === "Enter") openHit(hits[at]);
  }}>
    <style>{css}</style>
    <input autoFocus value={q} style={{ width: "100%", fontSize: 17 }} placeholder="Tìm nhanh… (Enter mở, Esc đóng)"
      onFocus={e => e.target.select()} onChange={e => setQ(e.target.value)} />
    <ul style={{ marginTop: 8 }}>{hits.map((h, i) => <li key={h.id} className={`hit ${i === at ? "on" : ""}`} style={{ padding: "3px 10px", marginBottom: 3 }} onClick={() => openHit(h)}>
      <b>{h.name}</b><small style={{ whiteSpace: "nowrap", overflow: "hidden" }}>{h.path}</small></li>)}</ul>
  </div>;
}
function App() {
  const [q, setQ] = useState("");
  const [hits, setHits] = useState<Hit[] | null>(null);
  const [status, setStatus] = useState("");
  const [busy, setBusy] = useState(false);
  const [tab, setTab] = useState("search");
  const [ext, setExt] = useState("");
  const [roots, setRoots] = useState<string[]>([]);
  const [bad, setBad] = useState<string[]>([]);
  const [list, setList] = useState("");
  const [rows, setRows] = useState<{ term: string; found: [string, string][] }[]>([]);
  const [view, setView] = useState<{ hit: Hit; at: number; segs: [number, string, string][] } | null>(null);
  const [mode, setMode] = useState(saved("mode", "hybrid"));
  const [threshold, setThreshold] = useState(Number(saved("threshold", "80")));
  const [theme, setTheme] = useState(saved("theme", "system"));
  const [last, setLast] = useState<{ query: string; options: object } | null>(null);
  const [root, setRoot] = useState("");
  const [days, setDays] = useState(0);
  const [size, setSize] = useState("");
  const [accent, setAccent] = useState(saved("accent", "") === "1");
  useEffect(() => { keep("accent", accent ? "1" : ""); }, [accent]);
  const [ai, setAi] = useState<{ question: string; context: string; answer: string; busy: boolean } | null>(null);
  const busyRef = useRef(false);
  async function askAi() {
    if (!last) return;
    try {
      const context = await invoke<string>("gemini_context", { ...last });
      setView(null);
      setAi({ question: last.query, context, answer: "", busy: false });
    } catch (e) { setSearchError(String(e)); }
  }
  async function sendAi() {
    if (!ai || ai.busy) return;
    setAi({ ...ai, busy: true, answer: "" });
    let answer: string;
    try { answer = await invoke<string>("gemini_ask", { question: ai.question, context: ai.context }); }
    catch (e) { answer = String(e); }
    setAi(a => a && { ...a, answer, busy: false });
  }
  useEffect(() => { document.documentElement.dataset.theme = theme; keep("theme", theme); }, [theme]);
  useEffect(() => { keep("mode", mode); keep("threshold", String(threshold)); }, [mode, threshold]);
  const fail = (e: unknown) => setStatus(`Lỗi: ${e}`);
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState("");
  const [past, setPast] = useState<string[]>([]);
  const [logLines, setLogs] = useState<string[]>([]);
  useEffect(() => {
    load();
    const stop = listen<[number, string]>("progress", e => setStatus(`Đang quét, đã xét ${e.payload[0]} file: ${e.payload[1]}`));
    const done = listen("scanned", () => { setStatus(""); load(); });
    return () => { stop.then(f => f()); done.then(f => f()); };
  }, []);
  function go(id: string) {
    setTab(id);
    if (id === "sources") load();
    if (id === "history") invoke<string[]>("history").then(setPast).catch(fail);
    if (id === "logs") invoke<string[]>("logs").then(setLogs).catch(fail);
  }
  const load = () => Promise.all([invoke<string[]>("sources").then(setRoots), invoke<string[]>("unreadable").then(setBad)]).catch(fail);

  async function scan(paths: string[]) {
    setBusy(true); busyRef.current = true;
    const done: string[] = [];
    for (const [i, path] of paths.entries()) {
      setStatus(`Đang lập chỉ mục ${i + 1}/${paths.length}: ${path}`);
      try {
        const r = await invoke<Report>("index_folder", { path });
        done.push(`${path}: đọc mới ${r.indexed}, không đổi ${r.unchanged}, chỉ có tên ${r.name_only}, đã gỡ ${r.removed}, lỗi ${r.errors}`);
      } catch (e) { done.push(`${path}: ${e}`); }
    }
    setStatus(done.join(". "));
    setBusy(false); busyRef.current = false; load();
  }
  async function show(hit: Hit, at = 0) {
    try { setView({ hit, at, segs: await invoke<[number, string, string][]>("preview", { id: hit.id, seg: hit.matches[at].seg }) }); }
    catch (e) { setSearchError(`Không xem trước được: ${e}`); }
  }
  async function exportResults() {
    const target = await save({ defaultPath: "ket-qua.csv", filters: [{ name: "CSV", extensions: ["csv"] }] });
    if (target && last) await invoke("export_results", { ...last, target }).catch(e => setSearchError(String(e)));
  }
  const openFile = (hit: Hit) => invoke("open_file", { id: hit.id }).catch(e => setSearchError(String(e)));
  const check = () => invoke<typeof rows>("bulk", { list }).then(setRows).catch(fail);
  async function exportCsv() {
    const target = await save({ defaultPath: "ket-qua.csv", filters: [{ name: "CSV", extensions: ["csv"] }] });
    if (target) invoke("export_bulk", { list, target }).then(() => setStatus(`Đã lưu ${target}`)).catch(fail);
  }

  async function add() {
    const path = await open({ directory: true });
    if (path) scan([path]);
  }
  async function find(text = q) {
    if (searching || !text.trim()) return;
    setSearching(true); setSearchError(""); setHits(null); setView(null); setAi(null);
    // lỗi tìm kiếm để riêng, tiến độ quét không ghi đè được
    const [min_size, max_size] = SIZES[size];
    // mtime lưu theo nano giây
    const after = days ? (Date.now() - days * 86400000) * 1e6 : 0;
    const options = { mode, threshold: threshold / 100, ext, root, after, min_size, max_size, accent };
    try { setHits(await invoke<Hit[]>("search", { query: text, options })); setLast({ query: text, options }); }
    catch (e) { setSearchError(`Không tìm được: ${e}`); }
    finally { setSearching(false); }
  }

  useEffect(() => {
    if (!q.trim()) { setHits(null); return; }
    let stale = false;
    const t = setTimeout(() => {
      const [min_size, max_size] = SIZES[size];
      const options = { mode, threshold: threshold / 100, ext, root, after: days ? (Date.now() - days * 86400000) * 1e6 : 0, min_size, max_size, accent };
      invoke<Hit[]>("search", { query: q, options, keep: false })
        .then(h => { if (!stale) { setHits(h); setLast({ query: q, options }); setSearchError(""); } })
        .catch(e => setSearchError(`Không tìm được: ${e}`));
    }, 300);
    return () => { stale = true; clearTimeout(t); };
  }, [q, mode, threshold, ext, root, days, size, accent]);

  const plain = (w: string) => w.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().replace(/đ/g, "d").replace(/[^\p{L}\p{N}]/gu, "");
  const marked = view?.hit.terms ?? [];
  const isMarked = (w: string) => { const p = plain(w); return !!p && marked.some(t => p === t || (t.length >= 3 && !/\d/.test(t) && p.startsWith(t)) || (/\d/.test(t) && w.split(/[^\p{L}\p{N}]+/u).some(x => plain(x) === t))); };
  const current = view?.hit.matches[view.at].seg;

  return <>
    <style>{css}</style>
    <div className="app">
    <aside>
      <h1>FindAll</h1>
      {[["search", "Tìm kiếm"], ["bulk", "Tìm hàng loạt"], ["sources", "Nguồn dữ liệu"], ["history", "Lịch sử"], ["logs", "Nhật ký"], ["settings", "Cài đặt"]].map(([id, label]) =>
        <button key={id} aria-pressed={tab === id} onClick={() => go(id)}>{label}</button>)}
      <select aria-label="Giao diện" style={{ marginTop: "auto" }} value={theme} onChange={e => setTheme(e.target.value)}>
        <option value="system">Theo Windows</option><option value="light">Sáng</option><option value="dark">Tối</option>
      </select>
      <button className="primary" style={{ textAlign: "center" }} onClick={add} disabled={busy}>+ Thêm thư mục</button>
    </aside>
    <main>
    <p className="status" role="status">{status || (roots.length ? `Nguồn đã lập chỉ mục: ${roots.join(", ")}` : "Bấm \"+ Thêm thư mục\" để bắt đầu.")}</p>

    {tab === "search" ? <>
      <div className="bar">
        <input className="q" autoFocus value={q} placeholder="Nhập tên file hoặc nội dung cần tìm"
          onChange={e => setQ(e.target.value)} onKeyDown={e => e.key === "Enter" && find()} />
        <button className="primary" disabled={searching} onClick={() => find()}>{searching ? "Đang tìm…" : "Tìm"}</button>
      </div>
      <div className="bar">
        <select aria-label="Chế độ tìm" value={mode} onChange={e => setMode(e.target.value)}>
          <option value="hybrid">Kết hợp</option><option value="exact">Chính xác</option><option value="fuzzy">Gần giống</option>
        </select>
        {mode !== "exact" && <label>Giống ≥ {threshold}% <input type="range" min={50} max={100} step={5} value={threshold} onChange={e => setThreshold(Number(e.target.value))} /></label>}
        <label><input type="checkbox" checked={accent} onChange={e => setAccent(e.target.checked)} /> Đúng dấu</label>
        <select aria-label="Loại file" value={ext} onChange={e => setExt(e.target.value)}>
          <option value="">Mọi loại</option><option value=".pdf">PDF</option><option value=".docx">Word</option>
          <option value=".xlsx,.xls">Excel</option><option value=".doc,.docx">Mọi file Word</option><option value=".png,.jpg,.jpeg,.bmp,.tif,.tiff">Ảnh</option><option value=".pptx">PowerPoint</option><option value=".txt,.csv">TXT, CSV</option>
        </select>
        <select aria-label="Thư mục" value={root} onChange={e => setRoot(e.target.value)}>
          <option value="">Mọi nguồn</option>{roots.map(r => <option key={r} value={r}>{r}</option>)}
        </select>
        <select aria-label="Ngày sửa" value={days} onChange={e => setDays(Number(e.target.value))}>
          <option value={0}>Mọi lúc</option><option value={7}>7 ngày</option><option value={30}>30 ngày</option><option value={365}>1 năm</option>
        </select>
        <select aria-label="Dung lượng" value={size} onChange={e => setSize(e.target.value)}>
          <option value="">Mọi cỡ</option><option value="small">Dưới 1 MB</option><option value="mid">1–10 MB</option><option value="big">Trên 10 MB</option>
        </select>
      </div>
      {searching && <p role="status">Đang tìm…</p>}
      {searchError && <p role="alert">{searchError}</p>}
      {hits && <p>{hits.length ? `${hits.length}${hits.length >= 100 ? "+" : ""} tài liệu` : "Không thấy kết quả. Thử ít từ hơn, hạ tỷ lệ gần giống hoặc bỏ bộ lọc."}{hits.length > 0 && <> <button onClick={exportResults}>Xuất CSV</button> <button onClick={askAi}>Hỏi Gemini…</button></>}</p>}
      {!hits && !searching && <p><small>Mẹo: "cụm từ" trong ngoặc kép · hop OR thue · hop -nhap (loại từ) · gõ không dấu vẫn ra.</small></p>}
      <div className={view || ai ? "split" : "page"}>
        <div><ul>{hits?.map(h => <li key={h.id} className={`hit ${view?.hit.id === h.id ? "on" : ""}`} onClick={() => show(h)} onDoubleClick={() => openFile(h)}>
          <b>{h.name}</b>{h.fuzzy && ` · giống ${h.score}%`}
          <small>{h.path}</small>
          <small>{new Date(h.mtime / 1e6).toLocaleDateString("vi-VN")} · {kb(h.size)} · {h.matches.length} vị trí · {h.matches[0].loc}</small>
          <p>{h.matches[0].snippet.map(([w, m], j) => <span key={j}>{m ? <mark>{w}</mark> : w} </span>)}</p>
        </li>)}</ul></div>
        {ai && !view && <div className="view">
          <label>Câu hỏi<textarea rows={2} value={ai.question} onChange={e => setAi({ ...ai, question: e.target.value })} /></label>
          <small>Bấm Gửi thì câu hỏi, prompt và các đoạn trích dưới đây được gửi tới Google. Không gửi cả file, không gửi đường dẫn.</small>
          <div className="bar"><button className="primary" disabled={ai.busy} onClick={sendAi}>{ai.busy ? "Đang chờ…" : "Gửi cho Gemini"}</button><button onClick={() => setAi(null)}>Đóng</button></div>
          {ai.answer && <><b>Trả lời</b><pre>{ai.answer}</pre></>}
          <small>Đoạn trích sẽ gửi ({ai.context.length} ký tự)</small><pre>{ai.context}</pre>
        </div>}
        {view && <div className="view">
          <div className="head">
            <b>{view.hit.name}</b>
            <div className="bar">
              <button onClick={() => show(view.hit, (view.at + view.hit.matches.length - 1) % view.hit.matches.length)} disabled={view.hit.matches.length < 2}>◀</button>
              <span>Vị trí {view.at + 1}/{view.hit.matches.length}</span>
              <button onClick={() => show(view.hit, (view.at + 1) % view.hit.matches.length)} disabled={view.hit.matches.length < 2}>▶</button>
              <button className="primary" onClick={() => openFile(view.hit)}>Mở file</button>
              <button onClick={() => invoke("reveal", { path: view.hit.path }).catch(e => setSearchError(String(e)))}>Mở thư mục</button>
              <button onClick={() => setView(null)}>Đóng</button>
            </div>
          </div>
          {view.segs.map(([id, loc, body]) => <div key={id} className={id === current ? "cur" : ""}
            ref={el => { if (el && id === current) el.scrollIntoView({ block: "center" }); }}>
            <small>{loc}</small>
            <pre>{body.split(/(\s+)/).map((w, j) => isMarked(w) ? <mark key={j}>{w}</mark> : w)}</pre></div>)}
        </div>}
      </div>
    </> : <div className="page">{tab === "settings" ? <SettingsPage /> : tab === "bulk" ? <>
      <p>Dán mỗi dòng một mã hoặc cụm từ (tối đa 500 dòng). Chỉ khớp chính xác.</p>
      <textarea rows={8} value={list} onChange={e => { setList(e.target.value); setRows([]); }} />
      <button onClick={check}>Kiểm tra danh sách</button>{" "}
      <button onClick={exportCsv} disabled={!rows.length}>Xuất CSV</button>
      <ul>{rows.map((r, i) => <li key={i}>
        <b>{r.term}</b>: {r.found.length ? `thấy ở ${r.found.length} vị trí` : "không thấy"}
        {r.found.map(([path, loc], j) => <small key={j}>{path} ({loc})</small>)}
      </li>)}</ul>
    </> : tab === "history" ? <>
      <button disabled={!past.length} onClick={() => invoke("clear_history").then(() => setPast([])).catch(fail)}>Xóa lịch sử</button>
      <ul>{past.map(p => <li key={p}><button onClick={() => { setQ(p); go("search"); find(p); }}>{p}</button></li>)}</ul>
    </> : tab === "logs" ? <>
      <button onClick={() => go("logs")}>Làm mới</button>
      <pre>{logLines.join("\n") || "Chưa có nhật ký."}</pre>
    </> : <>
      <button disabled={busy || !roots.length} onClick={() => scan(roots)}>Cập nhật tất cả</button>
      <ul>{roots.map(r => <li key={r}>{r}{" "}
        <button disabled={busy} onClick={() => invoke("remove_source", { root: r }).then(load).catch(fail)}>Gỡ khỏi chỉ mục</button>
      </li>)}</ul>
      <h3>File chỉ tìm được theo tên</h3>
      <p>Định dạng chưa hỗ trợ, bản scan, quá lớn hoặc lỗi đọc. Danh sách chỉ hiển thị 500 file đầu; việc lập chỉ mục không bị giới hạn số file.</p>
      {bad.map(p => <small key={p}>{p}</small>)}
    </>}</div>}
    </main>
    </div>
  </>;
}
createRoot(document.getElementById("root")!).render(getCurrentWindow().label === "quick" ? <Quick /> : <App />);
