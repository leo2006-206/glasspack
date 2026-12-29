//! `Command` as in std, but no program that a test starts runs for good: what is still there after `LIMIT` is ended with all that it started, and the log of the test says which command it was. A test that waits for it goes on then, and fails.
//! A program that has ended may have left another one that still holds a pipe which the test reads. `output` waits for that no longer than the limit, and whoever reads by himself is helped by this: a test program that has started something, and for twice the limit neither starts anything nor has anything running, ends itself. On Windows it takes with it all that is left: there it holds the output of the test program too, and who reads that (a `| grep` in the CI) would wait after its end.
//! Without that a program that hangs stops the whole job, and nobody learns which one it was (70). `one_place.rs` sees to it that no test uses the one of std.
use std::{ffi::OsStr, fmt, io, path::Path, process::{self, Child, ExitStatus, Output, Stdio}, sync::{mpsc, Arc, Mutex, Once}, time::{Duration, Instant}};

/// Far more than any of them needs, also on a slow machine.
const LIMIT: Duration = Duration::from_secs(300);
/// `GLASS_TEST_LIMIT`: other seconds, for the test of this.
fn usual() -> Duration { std::env::var("GLASS_TEST_LIMIT").map_or(LIMIT, |s| Duration::from_secs(s.parse().unwrap())) }
pub struct Command { c: process::Command, limit: Duration, /** Which of the standard input, output and error were set. */ set: [bool; 3] }
impl fmt::Debug for Command { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.c.fmt(f) } }
impl Command {
    pub fn new(p: impl AsRef<OsStr>) -> Command { Command { c: process::Command::new(p), limit: usual(), set: [false; 3] } }
    /// Another limit, for the test of this.
    pub fn limit(&mut self, t: Duration) -> &mut Command { self.limit = t; self }
    pub fn arg(&mut self, a: impl AsRef<OsStr>) -> &mut Command { self.c.arg(a); self }
    pub fn args(&mut self, a: impl IntoIterator<Item = impl AsRef<OsStr>>) -> &mut Command { self.c.args(a); self }
    pub fn env(&mut self, k: impl AsRef<OsStr>, v: impl AsRef<OsStr>) -> &mut Command { self.c.env(k, v); self }
    pub fn envs(&mut self, v: impl IntoIterator<Item = (impl AsRef<OsStr>, impl AsRef<OsStr>)>) -> &mut Command { self.c.envs(v); self }
    pub fn env_remove(&mut self, k: impl AsRef<OsStr>) -> &mut Command { self.c.env_remove(k); self }
    pub fn current_dir(&mut self, d: impl AsRef<Path>) -> &mut Command { self.c.current_dir(d); self }
    pub fn stdin(&mut self, s: impl Into<Stdio>) -> &mut Command { self.set[0] = true; self.c.stdin(s); self }
    pub fn stdout(&mut self, s: impl Into<Stdio>) -> &mut Command { self.set[1] = true; self.c.stdout(s); self }
    pub fn stderr(&mut self, s: impl Into<Stdio>) -> &mut Command { self.set[2] = true; self.c.stderr(s); self }
    pub fn get_program(&self) -> &OsStr { self.c.get_program() }
    #[cfg(unix)] pub unsafe fn pre_exec(&mut self, f: impl FnMut() -> io::Result<()> + Send + Sync + 'static) -> &mut Command { std::os::unix::process::CommandExt::pre_exec(&mut self.c, f); self }
    #[cfg(windows)] pub fn raw_arg(&mut self, a: impl AsRef<OsStr>) -> &mut Command { std::os::windows::process::CommandExt::raw_arg(&mut self.c, a); self }
    #[cfg(windows)] pub fn creation_flags(&mut self, n: u32) -> &mut Command { std::os::windows::process::CommandExt::creation_flags(&mut self.c, n); self }
    pub fn spawn(&mut self) -> io::Result<Child> { #[cfg(windows)] with_all_that_is_left(); let c = self.c.spawn()?; watch(&c, format!("{:?}", self.c), self.limit); Ok(c) }
    pub fn status(&mut self) -> io::Result<ExitStatus> { self.spawn()?.wait() }
    /// What was not set is as std has it here: no input, and the rest is caught. But when the limit is over nobody waits for a pipe any more that another one still holds: then this is what came until then.
    pub fn output(&mut self) -> io::Result<Output> {
        if !self.set[0] { self.c.stdin(Stdio::null()); } if !self.set[1] { self.c.stdout(Stdio::piped()); } if !self.set[2] { self.c.stderr(Stdio::piped()); }
        let end = Instant::now() + self.limit; let mut c = self.spawn()?; drop(c.stdin.take()); let (done, all) = mpsc::channel::<()>(); let (o, e) = (read(c.stdout.take(), &done), read(c.stderr.take(), &done)); drop(done); let status = c.wait()?;
        // nothing is sent: when both have read to the end nobody is left who could
        if let Err(mpsc::RecvTimeoutError::Timeout) = all.recv_timeout(end.max(Instant::now()) + Duration::from_secs(2) - Instant::now()) { say(format!("\nit has ended, but after {:?} something that it started still holds its output, so nobody waits for that any more: {:?}\n", self.limit, self.c)); }
        let get = |v: Arc<Mutex<Vec<u8>>>| std::mem::take(&mut *v.lock().unwrap()); Ok(Output { status, stdout: get(o), stderr: get(e) })
    }
}
fn read(r: Option<impl io::Read + Send + 'static>, done: &mpsc::Sender<()>) -> Arc<Mutex<Vec<u8>>> {
    let v = Arc::new(Mutex::new(vec![])); if let Some(mut r) = r { let (v, done) = (v.clone(), done.clone()); std::thread::spawn(move || { let _done = done; let mut b = [0; 1 << 16]; loop { match r.read(&mut b) { Ok(0) => break, Ok(n) => v.lock().unwrap().extend_from_slice(&b[..n]), Err(e) if e.kind() == io::ErrorKind::Interrupted => {} Err(e) => panic!("{e}") } } }); } v
}

struct Watched { p: Running, line: String, since: Instant, limit: Duration }
/// What runs, the last ones that were started, and when something last ran.
static ALL: Mutex<(Vec<Watched>, Vec<String>, Option<Instant>)> = Mutex::new((vec![], vec![], None));
fn say(s: String) { let _ = io::Write::write_all(&mut io::stderr(), s.as_bytes()); }
fn watch(c: &Child, line: String, limit: Duration) {
    { let mut a = ALL.lock().unwrap(); if a.1.len() == 10 { a.1.remove(0); } a.1.push(line.clone()); a.2 = Some(Instant::now()); a.0.push(Watched { p: Running::of(c), line, since: Instant::now(), limit }); }
    static ONCE: Once = Once::new(); ONCE.call_once(|| { std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_millis(500)); let mut a = ALL.lock().unwrap();
        a.0.retain(|w| { if !w.p.is_there() { return false } if w.since.elapsed() < w.limit { return true }
            say(format!("\nstill running after {:?}, so it is ended: {}\n", w.limit, w.line)); w.p.end(); false });
        if !a.0.is_empty() { a.2 = Some(Instant::now()); } else if a.2.is_some_and(|t| t.elapsed() >= 2 * usual()) {
            say(format!("\nfor {:?} nothing was started and nothing runs, but the tests are not at their end: most likely something that was started holds a pipe. They are ended. The last ones started:\n{}\n", 2 * usual(), a.1.join("\n"))); process::exit(101) }
    }); });
}
/// Puts this program into a job that ends all that is in it when its last handle is closed: ours, when we end. What we start is in it too.
#[cfg(windows)] fn with_all_that_is_left() {
    use windows_sys::Win32::System::{JobObjects::*, Threading::GetCurrentProcess}; static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let j = CreateJobObjectW(std::ptr::null(), std::ptr::null()); let mut i: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed(); i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        assert!(!j.is_null() && SetInformationJobObject(j, JobObjectExtendedLimitInformation, &i as *const _ as _, size_of_val(&i) as u32) != 0 && AssignProcessToJobObject(j, GetCurrentProcess()) != 0, "{}", io::Error::last_os_error());
    });
}

/// A program that this one has started. Its number is never that of another one: who has ended keeps it until somebody has waited for him, and then it is none of our children.
#[cfg(unix)] struct Running(libc::pid_t);
#[cfg(unix)] impl Running {
    fn of(c: &Child) -> Running { Running(c.id() as _) }
    fn is_there(&self) -> bool { unsafe { let mut s: libc::siginfo_t = std::mem::zeroed(); libc::waitid(libc::P_PID, self.0 as _, &mut s, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) == 0 && s.si_pid() == 0 } }
    /// With its children, and theirs: they may hold the other end of a pipe that the test reads.
    fn end(&self) {
        let o = process::Command::new("ps").args(["-axo", "pid=,ppid="]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        let list: Vec<(libc::pid_t, libc::pid_t)> = o.lines().filter_map(|l| { let mut n = l.split_whitespace().map(|x| x.parse().ok()); Some((n.next()??, n.next()??)) }).collect();
        let mut v = vec![self.0]; let mut i = 0; while i < v.len() { let p = v[i]; v.extend(list.iter().filter(|x| x.1 == p).map(|x| x.0)); i += 1 } for p in v { unsafe { libc::kill(p, libc::SIGKILL); } }
    }
}
/// Its number stays its own as long as somebody has a handle for it.
#[cfg(windows)] struct Running(std::os::windows::io::OwnedHandle, u32);
#[cfg(windows)] impl Running {
    fn of(c: &Child) -> Running { Running(std::os::windows::io::AsHandle::as_handle(c).try_clone_to_owned().unwrap(), c.id()) }
    fn is_there(&self) -> bool { unsafe { windows_sys::Win32::System::Threading::WaitForSingleObject(std::os::windows::io::AsRawHandle::as_raw_handle(&self.0), 0) == windows_sys::Win32::Foundation::WAIT_TIMEOUT } }
    fn end(&self) { let _ = process::Command::new("taskkill").args(["/t", "/f", "/pid", &self.1.to_string()]).output(); }
}
