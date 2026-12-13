//! 原子写文件。
//!
//! 直接 `fs::write` 是「截断 → 写入」，并发读者可能读到**半截内容**。
//! 对 JSON 存储而言，半截内容会解析失败；若加载方对解析失败静默回退到空结构，
//! 就会表现为「刚写入的数据凭空消失」（例如并行测试下 todo 列表忽空忽有）。
//!
//! 本模块实现「写同目录临时文件 → `rename` 覆盖」的原子替换：
//! 读者只能看到替换前的完整内容或替换后的完整内容，不会看到中间态。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use sisyphus_tools_core::{ToolError, ToolResult};

/// 原子写入文件内容。
///
/// 临时文件名带进程 id 与纳秒时间戳，避免同进程内并发写互相覆盖。
pub fn write_atomic(path: &Path, content: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let mut tmp_name = path.file_name().map(|name| name.to_os_string()).unwrap_or_default();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    tmp_name.push(format!(".tmp-{}-{stamp}", std::process::id()));
    let tmp_path = path.with_file_name(tmp_name);

    fs::write(&tmp_path, content)?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        // 覆盖失败时清理临时文件，避免留下垃圾文件
        let _ = fs::remove_file(&tmp_path);
        // Windows 上目标文件被其它进程占用时 rename 会失败（共享冲突）。
        // 此时降级为直接写：牺牲原子性但保住功能（否则整次保存直接报错）。
        if cfg!(windows) {
            return fs::write(path, content);
        }
        return Err(err);
    }
    Ok(())
}

/// 默认锁获取总超时：会话文件读写都是小文件，正常持有时间为毫秒级，
/// 5 秒足够等过并发短临界区，超时则基本可判定为残留锁或活锁。
pub const DEFAULT_LOCK_TIMEOUT: Duration = Duration::from_secs(5);

/// 锁文件存活上限（残留锁回收的兜底判据）：正常临界区远小于此值；
/// 超过即视为持锁进程已死但未及清理（信号杀进程、断电等），允许回收。
const LOCK_STALE_AFTER: Duration = Duration::from_secs(60);

/// 跨进程文件锁守卫：对数据文件同目录的 `<file>.lock` 用 `create_new`
/// 抢占式获取（参考同 crate `precommit.rs` 的 `create_new` 模式）。
///
/// 原子写（[`write_atomic`]）只能保证读者看不到半截文件，管不了
/// 「读取 → 修改 → 写回」的竞态窗口：两个进程各读旧版、各改一半、
/// 后写者覆盖先写者即丢更新。本守卫把整个 load-modify-save 窗口
/// 串行化到同一把锁下。
///
/// 获取语义：先在进程内用 `Mutex` 串行化同进程调用（同进程不同线程
/// 写同一文件同样要互斥等待；仅靠下方文件锁、退避上限 100ms 时
/// 50 次短临界区往返也会把等待方挤出频率窗口而误报超时），再按
/// 递增间隔（5ms 起、翻倍、上限 100ms）重试 `create_new` 抢占跨进程
/// 锁文件，回收残留锁后重试，直至超时参数耗尽，超时返回
/// [`ToolError::Timeout`]；其它 IO 错误原样以 [`ToolError::Io`] 上抛。
/// 锁文件写入 `pid:tid` 与唯一令牌便于诊断，Drop 时仅当文件内容
/// 仍是本守卫令牌才删除（防残留锁被他人回收后本守卫误删新持有者的锁）。
///
/// 残留锁恢复：进程被信号杀死/崩溃时 Drop 不执行、锁文件残留，
/// 后续获取方会在重试中回收——持锁 pid 已不存在（Unix 判
/// `/proc/<pid>`）或锁文件 mtime 超过 [`LOCK_STALE_AFTER`] 时删掉
/// 残留文件再抢占（`create_new` 原子性保证回收竞态下只有一个赢家）。
#[derive(Debug)]
pub struct StorageLock {
    lock_path: PathBuf,
    token: String,
    #[allow(dead_code)]
    process_handle: std::sync::MutexGuard<'static, ()>,
}

impl StorageLock {
    /// 锁文件路径：数据文件同目录下 `<file>.lock`。
    pub fn lock_path_for(data_path: &Path) -> PathBuf {
        let mut lock_name = data_path
            .file_name()
            .map(|name| name.to_os_string())
            .unwrap_or_else(|| data_path.as_os_str().to_os_string());
        lock_name.push(".lock");
        match data_path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.join(lock_name),
            _ => PathBuf::from(lock_name),
        }
    }

    /// 以默认超时（[`DEFAULT_LOCK_TIMEOUT`]）获取锁。
    pub fn acquire_default(data_path: &Path) -> ToolResult<Self> {
        Self::acquire(data_path, DEFAULT_LOCK_TIMEOUT)
    }

    /// 进程内互斥：同一数据文件路径的全部获取先在此定序，
    /// 同进程内不再竞争下方跨进程文件锁的重试窗口。
    fn process_guard(data_path: &Path) -> std::sync::MutexGuard<'static, ()> {
        use std::collections::HashMap;
        use std::sync::{Mutex, OnceLock};
        static POOL: OnceLock<Mutex<HashMap<PathBuf, std::sync::Arc<Mutex<()>>>>> = OnceLock::new();
        let pool = POOL.get_or_init(|| Mutex::new(HashMap::new()));
        let key = match data_path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.join(data_path),
            _ => data_path.to_path_buf(),
        };
        let mutex = {
            let mut map = pool.lock().unwrap_or_else(|e| e.into_inner());
            map.entry(key).or_insert_with(|| std::sync::Arc::new(Mutex::new(()))).clone()
        };
        // Arc 由池子长期持有，Mutex 本体地址稳定，可安全泄漏引用为 'static。
        // 用 Arc 实际的 Mutex（经 transmute 仅延长至其被池持有期间的生命周期）。
        let raw: *const Mutex<()> = std::sync::Arc::as_ptr(&mutex);
        // SAFETY: 池子持有 Arc 永不释放，指针在其生命周期内有效。
        let referent: &'static Mutex<()> = unsafe { &*raw };
        referent.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 在 `timeout` 内抢占式获取锁；超时参数可调便于测试短超时。
    pub fn acquire(data_path: &Path, timeout: Duration) -> ToolResult<Self> {
        // 先进程内定序：同一进程的线程不再靠跨进程锁重试窗口碰运气。
        let process_handle = Self::process_guard(data_path);
        if let Some(parent) = data_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(ToolError::Io)?;
            }
        }
        let lock_path = Self::lock_path_for(data_path);
        let token = new_lock_token();
        let deadline = Instant::now() + timeout;
        let mut backoff = Duration::from_millis(5);
        loop {
            match fs::OpenOptions::new().write(true).create_new(true).open(&lock_path) {
                Ok(mut file) => {
                    let content = format!("{}\n{token}\n", lock_owner_id());
                    if let Err(e) =
                        file.write_all(content.as_bytes()).and_then(|()| file.sync_all())
                    {
                        drop(file);
                        let _ = fs::remove_file(&lock_path);
                        return Err(ToolError::Io(e));
                    }
                    return Ok(Self {
                        lock_path,
                        token,
                        process_handle,
                    });
                },
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if reclaim_stale_lock(&lock_path) {
                        continue;
                    }
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(ToolError::Timeout(format!(
                            "timed out acquiring storage lock {} after {timeout:?} (data file: {})",
                            lock_path.display(),
                            data_path.display()
                        )));
                    }
                    std::thread::sleep(backoff.min(deadline - now));
                    backoff = (backoff * 2).min(Duration::from_millis(100));
                },
                Err(e) => return Err(ToolError::Io(e)),
            }
        }
    }
}

impl Drop for StorageLock {
    fn drop(&mut self) {
        // 仅删自己的锁：文件已被残留回收重建为他人令牌时不误删。
        let owned = fs::read_to_string(&self.lock_path)
            .map(|content| content.lines().nth(1) == Some(self.token.as_str()))
            .unwrap_or(false);
        if owned {
            let _ = fs::remove_file(&self.lock_path);
        }
    }
}

fn lock_owner_id() -> String {
    format!("{}:{:?}", std::process::id(), std::thread::current().id())
}

fn new_lock_token() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let stamp =
        SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!(
        "{}-{}-{}",
        std::process::id(),
        stamp,
        SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

/// 回收残留锁：持锁 pid 已不存在，或锁文件 mtime 超过存活上限。
/// 返回是否判定为残留并已删除（删除失败不算，留待下轮重试再判）。
fn reclaim_stale_lock(lock_path: &Path) -> bool {
    let stale_by_pid = fs::read_to_string(lock_path)
        .map(|content| {
            let pid = content
                .lines()
                .next()
                .and_then(|line| line.trim().split(':').next())
                .and_then(|first| first.trim().parse::<u32>().ok());
            match pid {
                // 本进程（含其它线程）持有的锁绝不回收；
                // 空文件/未写完 pid 的瞬间（create_new 与写 pid 之间）不回收。
                Some(pid) if pid != std::process::id() => {
                    #[cfg(target_os = "linux")]
                    {
                        !Path::new(&format!("/proc/{pid}")).exists()
                    }
                    #[cfg(not(target_os = "linux"))]
                    {
                        let _ = pid;
                        false
                    }
                },
                _ => false,
            }
        })
        .unwrap_or(false);
    let stale_by_age = fs::metadata(lock_path)
        .and_then(|m| m.modified())
        .map(|mtime| mtime.elapsed().map(|age| age > LOCK_STALE_AFTER).unwrap_or(false))
        .unwrap_or(false);
    if stale_by_pid || stale_by_age {
        // remove_file 本身不保证与他人回收互斥，重新 create_new 抢占兜底。
        fs::remove_file(lock_path).is_ok()
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_content_and_leaves_no_temp_files() {
        let dir =
            std::env::temp_dir().join(format!("sisyphus-atomic-write-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("data.json");

        write_atomic(&target, b"{\"a\":1}").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "{\"a\":1}");

        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "不应残留临时文件");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn replaces_existing_content() {
        let dir = std::env::temp_dir().join(format!(
            "sisyphus-atomic-write-replace-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("data.json");

        write_atomic(&target, b"old").unwrap();
        write_atomic(&target, b"new").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn storage_lock_exists_in_scope_and_gone_after_drop() {
        let dir = tempfile::TempDir::new().expect("create temp dir");
        let target = dir.path().join("data.json");
        let lock_path = StorageLock::lock_path_for(&target);
        {
            let _guard =
                StorageLock::acquire(&target, Duration::from_millis(200)).expect("acquire");
            assert!(lock_path.exists(), "锁在作用域内应存在: {lock_path:?}");
            let content = fs::read_to_string(&lock_path).expect("read lock");
            assert_eq!(
                content.lines().next().and_then(|line| line.split(':').next()),
                Some(std::process::id().to_string().as_str())
            );
            assert_eq!(content.lines().nth(1).map(str::is_empty), Some(false));
        }
        assert!(!lock_path.exists(), "Drop 后锁应消失: {lock_path:?}");
    }

    #[test]
    fn storage_lock_times_out_when_preoccupied() {
        let dir = tempfile::TempDir::new().expect("create temp dir");
        let target = dir.path().join("data.json");
        let lock_path = StorageLock::lock_path_for(&target);
        // 预占锁：写当前 pid + 令牌（同进程 pid，回收判据不误删）。
        fs::write(&lock_path, format!("{}\noccupied\n", std::process::id())).expect("preoccupy");
        let started = Instant::now();
        let result = StorageLock::acquire(&target, Duration::from_millis(150));
        match &result {
            Err(ToolError::Timeout(msg)) => {
                assert!(
                    msg.contains("timed out acquiring storage lock"),
                    "实际: {msg}"
                );
            },
            other => panic!("抢锁应超时返回 ToolError::Timeout，实际: {other:?}"),
        }
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "短超时不应拖慢测试: {:?}",
            started.elapsed()
        );
        // 被拒方不得误删预占锁。
        assert!(lock_path.exists(), "超时后预占锁应仍在");
    }
}
