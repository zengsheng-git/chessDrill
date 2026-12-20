//! 杀法练习 · 复盘 — Tauri 装配与命令
//!
//! 命令一览:
//! 练习模块:
//! - `list_tiku`   内置题库列表
//! - `read_tiku`   读取单个题库全部题目
//! - `engine_move` 引擎在指定局面走一步(对手应手)
//! - `solve_line`  引擎求解完整参考杀法线(看答案)
//! 复盘模块:
//! - `library_dir` 棋谱库根目录(打包版首启播种内置棋谱)
//! - `scan_dir` / `scan_dirs` / `read_file_bytes` / `create_folder`
//! - `rename_game_file` / `rename_game_dir` / `delete_game_file` / `delete_game_dir`
//! - `reveal_in_explorer` / `save_pgn`
//! - `list_windows` / `start_recording` / `stop_recording`   录制棋谱
//! - `fetch_tiantian_qipu`                                    导入天天象棋链接
//! - `analyze_game` / `stop_analysis`                         软件棋检测
//! 视频导出模块:
//! - `generate_video` / `stop_video_generation`               棋谱/残局转竖版 MP4
//! - `reveal_video` / `save_video_as`                         视频产物打开与另存为
//! - `list_videos` / `delete_video`                           视频库管理
//! - `extract_audio`                                          指定视频转音频(可指定起始秒与时长)
//! - `pick_audio_files` / `merge_audio`                       多段音频合并为一个

mod analysis;
mod capture;
mod detect;
mod engine;
mod recognize;
mod recorder;
mod tiantian;
mod tiku;
mod video;
mod yolo;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use serde::Serialize;
use tauri::AppHandle;
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

// ---------------------------------------------------------------------------
// 练习模块: 引擎单例与题库
// ---------------------------------------------------------------------------

/// 引擎单例: 做题时对手应手与"看答案"求解共用, 互斥串行
/// (软件检测另起独立引擎进程, 见 analysis.rs)
static ENGINE: Mutex<Option<engine::Engine>> = Mutex::new(None);

/// 引擎搜索配置: 深度为主, 时限仅作兜底上限。
/// 杀法题棋子少分支少, 深搜通常 1~2 秒内自然完成, 复杂局面最多等到上限。
/// threads=0 时 engine::spawn 自动取 CPU 全核。
fn engine_cfg(depth: usize, movetime_ms: u64) -> engine::EngineConfig {
    engine::EngineConfig {
        depth,
        movetime_ms,
        threads: 0,
        hash_mb: 512,
        multipv: 1,
        alt_score_gap: 400,
    }
}

/// 对手应手: 26 层满强度防守(上限 2.5s)
fn move_cfg() -> engine::EngineConfig {
    engine_cfg(26, 2500)
}

/// 参考杀法线求解: 28 层深搜(上限 4s)
fn solve_cfg() -> engine::EngineConfig {
    engine_cfg(28, 4000)
}

#[derive(Debug, Serialize)]
pub struct SearchResult {
    /// 引擎首选着法(ICCS); null = 行棋方无合法着法(已被绝杀/困毙)
    pub bestmove: Option<String>,
    /// 最优线完整着法序列(ICCS)
    pub pv: Vec<String>,
    /// 行棋方视角评分(厘兵; 将杀约 ±30000)
    pub score_cp: isize,
    /// 行棋方 N 步内将杀(正)或被将杀(负); null = 非杀局面
    pub mate_in: Option<isize>,
}

fn mate_in_of(score: isize) -> Option<isize> {
    if score > 29900 {
        Some(30000 - score)
    } else if score < -29900 {
        Some(30000 + score)
    } else {
        None
    }
}

/// 获取(或惰性启动)引擎实例
fn with_engine<T>(
    f: impl FnOnce(&mut engine::Engine) -> Result<T, String>,
) -> Result<T, String> {
    let mut guard = ENGINE.lock().map_err(|_| "引擎锁异常".to_string())?;
    if guard.is_none() {
        *guard = Some(engine::Engine::spawn(&move_cfg())?);
    }
    f(guard.as_mut().expect("引擎实例缺失"))
}

#[tauri::command]
async fn list_tiku(app: tauri::AppHandle) -> Result<Vec<tiku::TikuMeta>, String> {
    tauri::async_runtime::spawn_blocking(move || tiku::list_tiku_impl(&app))
        .await
        .map_err(|e| format!("任务执行失败：{e}"))?
}

#[tauri::command]
async fn read_tiku(app: tauri::AppHandle, name: String) -> Result<Vec<tiku::Question>, String> {
    tauri::async_runtime::spawn_blocking(move || tiku::read_tiku_impl(&app, &name))
        .await
        .map_err(|e| format!("任务执行失败：{e}"))?
}

#[tauri::command]
async fn engine_move(fen: String) -> Result<SearchResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        with_engine(|eng| {
            let r = eng.search(&fen, &move_cfg())?;
            Ok(SearchResult {
                bestmove: match r.state {
                    engine::QueryState::Success => r.pvs.first().cloned(),
                    engine::QueryState::NoMoves => None,
                },
                pv: r.pvs,
                score_cp: r.score,
                mate_in: mate_in_of(r.score),
            })
        })
    })
    .await
    .map_err(|e| format!("任务执行失败：{e}"))?
}

#[tauri::command]
async fn solve_line(fen: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        with_engine(|eng| eng.solve_line(&fen, &solve_cfg(), 40))
    })
    .await
    .map_err(|e| format!("任务执行失败：{e}"))?
}

// ---------------------------------------------------------------------------
// 复盘模块: 棋谱库文件管理
// ---------------------------------------------------------------------------

const MAX_DEPTH: u32 = 8;

#[derive(Serialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub ext: String,
    pub size: u64,
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<FileEntry>) -> std::io::Result<()> {
    if depth > MAX_DEPTH {
        return Ok(());
    }
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, depth + 1, out)?;
        } else {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase());
            let ext = match ext.as_deref() {
                Some(e) if e == "xqf" || e == "pgn" => e,
                _ => continue,
            };
            let name = entry.file_name().to_string_lossy().to_string();
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            out.push(FileEntry {
                name,
                path: path.to_string_lossy().to_string(),
                ext: ext.to_string(),
                size,
            });
        }
    }
    Ok(())
}

#[tauri::command]
fn scan_dir(root: String) -> Result<Vec<FileEntry>, String> {
    let root_path = Path::new(&root);
    if !root_path.is_dir() {
        return Err(format!("目录不存在：{}", root));
    }
    let mut out = Vec::new();
    walk(root_path, 0, &mut out).map_err(|e| format!("扫描失败：{}", e))?;
    Ok(out)
}

#[tauri::command]
fn read_file_bytes(path: String) -> Result<Vec<u8>, String> {
    fs::read(&path).map_err(|e| format!("读取失败：{}", e))
}

/// 计算棋谱库根目录: 调试构建指向源码目录(避免写入 target 构建副本);
/// 打包版指向用户数据目录(可写且卸载升级不丢), 首次启动时把内置棋谱复制过去作为初始内容
fn library_dir_impl(app: &AppHandle) -> Result<PathBuf, String> {
    if cfg!(debug_assertions) {
        return Ok(Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("games"));
    }
    let user_games = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("解析用户数据目录失败：{}", e))?
        .join("games");
    if !user_games.is_dir() {
        // 首次使用(目录不存在): 用安装目录内的内置棋谱做种子拷贝
        let builtin = app
            .path()
            .resolve("resources/games", tauri::path::BaseDirectory::Resource)
            .map_err(|e| format!("解析内置棋谱目录失败：{}", e))?;
        if builtin.is_dir() {
            copy_dir_recursive(&builtin, &user_games)
                .map_err(|e| format!("初始化棋谱库失败：{}", e))?;
        } else {
            fs::create_dir_all(&user_games)
                .map_err(|e| format!("创建棋谱库目录失败：{}", e))?;
        }
    }
    Ok(user_games)
}

/// 递归复制目录内容(src 下所有条目复制到 dst, 单个文件失败不中断)
fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)?.flatten() {
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            let _ = fs::copy(&from, &to);
        }
    }
    Ok(())
}

/// 校验路径位于棋谱库根目录之下, 防止操作库外的任意文件
fn ensure_in_library(app: &AppHandle, path: &Path) -> Result<(), String> {
    let root = library_dir_impl(app)?;
    // 两边都 canonicalize 以消除 Windows 的 \\?\ 前缀差异和 .. 等相对片段
    let target = path.canonicalize().map_err(|e| format!("路径无效：{}", e))?;
    let root = root
        .canonicalize()
        .unwrap_or(root);
    if !target.starts_with(&root) {
        return Err("不允许操作棋谱库之外的文件".to_string());
    }
    Ok(())
}

/// 在资源管理器中打开路径: 文件定位所在文件夹并选中, 文件夹直接打开; 仅限棋谱库内
#[tauri::command]
fn reveal_in_explorer(app: AppHandle, path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    ensure_in_library(&app, &p)?;
    if p.is_file() {
        Command::new("explorer")
            .arg(format!("/select,{}", p.display()))
            .spawn()
            .map_err(|e| format!("打开文件夹失败：{}", e))?;
    } else if p.is_dir() {
        Command::new("explorer")
            .arg(p.as_os_str())
            .spawn()
            .map_err(|e| format!("打开文件夹失败：{}", e))?;
    } else {
        return Err(format!("路径不存在：{}", path));
    }
    Ok(())
}

/// 删除棋谱文件(移入系统回收站), 仅允许删除棋谱库内的 xqf/pgn 文件
#[tauri::command]
fn delete_game_file(app: AppHandle, path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err(format!("文件不存在：{}", path));
    }
    ensure_in_library(&app, &p)?;
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("xqf") | Some("pgn") => {}
        _ => return Err("只允许删除棋谱文件（xqf/pgn）".to_string()),
    }
    trash::delete(&p).map_err(|e| format!("删除失败：{}", e))
}

/// 返回棋谱库根目录, 目录不存在时自动创建
#[tauri::command]
fn library_dir(app: AppHandle) -> Result<String, String> {
    let dir = library_dir_impl(&app)?;
    fs::create_dir_all(&dir).map_err(|e| format!("创建棋谱库目录失败：{}", e))?;
    Ok(dir.to_string_lossy().to_string())
}

/// 弹出系统另存为对话框保存 PGN 文本, 初始目录可定位到棋谱库, 返回实际写入路径
#[tauri::command]
async fn save_pgn(
    app: AppHandle,
    file_name: String,
    content: String,
    initial_dir: Option<String>,
) -> Result<String, String> {
    // 原生文件对话框会阻塞当前线程, 挪到阻塞线程池避免卡住异步运行时
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app
            .dialog()
            .file()
            .add_filter("PGN 棋谱", &["pgn"])
            .set_file_name(&file_name);
        // 初始目录无效时回退到棋谱库根目录, 并确保目录存在, 保证对话框总能定位
        let dir = initial_dir
            .map(PathBuf::from)
            .filter(|d| d.is_dir())
            .or_else(|| library_dir_impl(&app).ok())
            .filter(|d| d.is_dir());
        if let Some(dir) = dir {
            let _ = fs::create_dir_all(&dir);
            dialog = dialog.set_directory(&dir);
        }
        let path = dialog
            .blocking_save_file()
            .ok_or_else(|| "已取消保存".to_string())?;
        let path = path
            .simplified()
            .into_path()
            .map_err(|e| format!("保存路径无效：{}", e))?;
        fs::write(&path, content.as_bytes()).map_err(|e| format!("写入失败：{}", e))?;
        Ok(path.to_string_lossy().to_string())
    })
        .await
        .map_err(|e| format!("保存任务执行失败：{}", e))?
}

/// 删除棋谱文件夹(整个目录移入系统回收站), 仅允许删除棋谱库内的子目录
#[tauri::command]
fn delete_game_dir(app: AppHandle, path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if !p.is_dir() {
        return Err(format!("文件夹不存在：{}", path));
    }
    let root = library_dir_impl(&app)?;
    let root = root.canonicalize().unwrap_or(root);
    let target = p.canonicalize().map_err(|e| format!("路径无效：{}", e))?;
    if target == root {
        return Err("不能删除棋谱库根目录".to_string());
    }
    if !target.starts_with(&root) {
        return Err("不允许操作棋谱库之外的文件夹".to_string());
    }
    trash::delete(&target).map_err(|e| format!("删除失败：{}", e))
}

/// 校验文件/文件夹新名称: 去首尾空白、禁空名/非法字符/结尾点号(Windows 会静默吞掉结尾点号)
fn validate_name(new_name: &str) -> Result<String, String> {
    let name = new_name.trim();
    if name.is_empty() {
        return Err("名称不能为空".to_string());
    }
    if name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
        return Err("名称不能包含 \\ / : * ? \" < > | 等字符".to_string());
    }
    if name.ends_with('.') {
        return Err("名称不能以点号结尾".to_string());
    }
    Ok(name.to_string())
}

/// 大小写不敏感地去掉名称末尾与 ext 相同的扩展名, 避免重命名后出现 xxx.pgn.pgn
fn strip_ext_ci<'a>(name: &'a str, ext: &str) -> &'a str {
    if let Some(pos) = name.rfind('.') {
        if name[pos + 1..].eq_ignore_ascii_case(ext) {
            return &name[..pos];
        }
    }
    name
}

/// 两个已存在路径是否指向同一文件(用于放行仅大小写不同的重命名)
fn same_existing(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// 重命名棋谱文件(保留原扩展名), 返回新完整路径; 仅允许棋谱库内的 xqf/pgn
#[tauri::command]
fn rename_game_file(app: AppHandle, path: String, new_name: String) -> Result<String, String> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err(format!("文件不存在：{}", path));
    }
    ensure_in_library(&app, &p)?;
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_string())
        .ok_or_else(|| "只允许重命名棋谱文件（xqf/pgn）".to_string())?;
    match ext.to_ascii_lowercase().as_str() {
        "xqf" | "pgn" => {}
        _ => return Err("只允许重命名棋谱文件（xqf/pgn）".to_string()),
    }
    let mut base = validate_name(&new_name)?;
    base = strip_ext_ci(&base, &ext).to_string();
    if base.is_empty() {
        return Err("名称不能为空".to_string());
    }
    let new_file_name = format!("{base}.{ext}");
    let target = p.with_file_name(&new_file_name);
    if target.symlink_metadata().is_ok() && !same_existing(&p, &target) {
        return Err(format!("同名文件已存在：{}", new_file_name));
    }
    fs::rename(&p, &target).map_err(|e| format!("重命名失败：{}", e))?;
    let renamed = target.to_string_lossy().to_string();
    Ok(match renamed.strip_prefix(r"\\?\") {
        Some(s) => s.to_string(),
        None => renamed,
    })
}

/// 重命名棋谱文件夹, 返回新完整路径; 仅允许棋谱库内的子目录(不含根目录)
#[tauri::command]
fn rename_game_dir(app: AppHandle, path: String, new_name: String) -> Result<String, String> {
    let p = PathBuf::from(&path);
    if !p.is_dir() {
        return Err(format!("文件夹不存在：{}", path));
    }
    let root = library_dir_impl(&app)?;
    let root = root.canonicalize().unwrap_or(root);
    let target_check = p.canonicalize().map_err(|e| format!("路径无效：{}", e))?;
    if target_check == root {
        return Err("不能重命名棋谱库根目录".to_string());
    }
    if !target_check.starts_with(&root) {
        return Err("不允许重命名棋谱库之外的文件夹".to_string());
    }
    let name = validate_name(&new_name)?;
    let target = p.with_file_name(&name);
    if target.symlink_metadata().is_ok() && !same_existing(&p, &target) {
        return Err(format!("同名文件夹已存在：{}", name));
    }
    fs::rename(&p, &target).map_err(|e| format!("重命名失败：{}", e))?;
    let renamed = target.to_string_lossy().to_string();
    Ok(match renamed.strip_prefix(r"\\?\") {
        Some(s) => s.to_string(),
        None => renamed,
    })
}

/// 递归收集所有子目录(含空目录), 供侧栏目录树展示
fn walk_dirs(dir: &Path, depth: u32, out: &mut Vec<String>) -> std::io::Result<()> {
    if depth > MAX_DEPTH {
        return Ok(());
    }
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.push(path.to_string_lossy().to_string());
            walk_dirs(&path, depth + 1, out)?;
        }
    }
    Ok(())
}

#[tauri::command]
fn scan_dirs(root: String) -> Result<Vec<String>, String> {
    let root_path = Path::new(&root);
    if !root_path.is_dir() {
        return Err(format!("目录不存在：{}", root));
    }
    let mut out = Vec::new();
    walk_dirs(root_path, 0, &mut out).map_err(|e| format!("扫描失败：{}", e))?;
    Ok(out)
}

/// 在棋谱库内新建文件夹, 返回新文件夹完整路径
#[tauri::command]
fn create_folder(
    app: AppHandle,
    parent_path: String,
    folder_name: String,
) -> Result<String, String> {
    let name = validate_name(&folder_name)?;
    let parent = PathBuf::from(&parent_path);
    if !parent.is_dir() {
        return Err(format!("目标文件夹不存在：{}", parent_path));
    }
    let root = library_dir_impl(&app)?;
    let root = root.canonicalize().unwrap_or(root);
    let parent = parent.canonicalize().map_err(|e| format!("路径无效：{}", e))?;
    if !parent.starts_with(&root) {
        return Err("不允许在棋谱库之外新建文件夹".to_string());
    }
    let target = parent.join(&name);
    if target.symlink_metadata().is_ok() {
        return Err(format!("同名文件或文件夹已存在：{}", name));
    }
    fs::create_dir(&target).map_err(|e| format!("创建文件夹失败：{}", e))?;
    let created = target.to_string_lossy().to_string();
    Ok(match created.strip_prefix(r"\\?\") {
        Some(s) => s.to_string(),
        None => created,
    })
}

// ---------------------------------------------------------------------------
// 资源路径与装配
// ---------------------------------------------------------------------------

/// 解析引擎资源路径: 开发版优先取源码树(target 里的资源副本只在 dev 启动时同步,
/// 运行中途新增的文件取不到), 源码树没有再回退资源目录; 打包版直接取安装资源目录
#[cfg(target_os = "windows")]
fn engine_resource_path(app: &tauri::AppHandle, rel: &str) -> Result<PathBuf, String> {
    if cfg!(debug_assertions) {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
        if src.is_file() {
            return Ok(src);
        }
    }
    app.path()
        .resolve(rel, tauri::path::BaseDirectory::Resource)
        .map_err(|e| format!("解析 {rel} 失败：{e}"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            #[cfg(target_os = "windows")]
            {
                // Pikafish 引擎与 NNUE 权重(练习对手应手/看答案/软件检测共用)
                let exe = engine_resource_path(app.handle(), "resources/libs/pikafish/pikafish-windows.exe");
                let nnue = engine_resource_path(app.handle(), "resources/libs/pikafish/pikafish.nnue");
                match (exe, nnue) {
                    (Ok(exe), Ok(nnue)) => {
                        if let Err(e) = engine::init(&exe, &nnue) {
                            eprintln!("[chessdrill] 引擎初始化失败：{e}");
                        }
                    }
                    (Err(e), _) | (_, Err(e)) => eprintln!("[chessdrill] 引擎资源路径解析失败：{e}"),
                }

                // 棋子检测模型与 onnxruntime 均按资源路径运行时加载(录制棋谱用)
                use tauri::path::BaseDirectory;
                let dll = app.path().resolve("resources/libs/onnxruntime.dll", BaseDirectory::Resource);
                let model = app.path().resolve("resources/libs/large.onnx", BaseDirectory::Resource);
                match (dll, model) {
                    (Ok(dll), Ok(model)) => {
                        // 初始化失败不阻断启动, 后续录制命令会以"模型未初始化"报错提示
                        if let Err(e) = yolo::init(&dll, &model) {
                            eprintln!("[chessdrill] 模型初始化失败：{e}");
                        }
                    }
                    (Err(e), _) | (_, Err(e)) => eprintln!("[chessdrill] 资源路径解析失败：{e}"),
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_tiku,
            read_tiku,
            engine_move,
            solve_line,
            library_dir,
            scan_dir,
            read_file_bytes,
            reveal_in_explorer,
            delete_game_file,
            delete_game_dir,
            rename_game_file,
            rename_game_dir,
            scan_dirs,
            create_folder,
            capture::list_windows,
            recognize::recognize_image,
            recorder::start_recording,
            recorder::stop_recording,
            tiantian::fetch_tiantian_qipu,
            analysis::analyze_game,
            analysis::stop_analysis,
            video::generate_video,
            video::stop_video_generation,
            video::reveal_video,
            video::save_video_as,
            video::list_videos,
            video::delete_video,
            video::extract_audio,
            video::pick_audio_files,
            video::merge_audio,
            save_pgn
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mate_in_of() {
        assert_eq!(mate_in_of(29995), Some(5)); // 5 步杀
        assert_eq!(mate_in_of(-29990), Some(10)); // 被杀 10 步
        assert_eq!(mate_in_of(350), None);
        assert_eq!(mate_in_of(0), None);
    }
}
