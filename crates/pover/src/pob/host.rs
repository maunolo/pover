//! The PoB worker: a second Pover process (`pover.exe --pob-worker <PoB folder>`) that runs the player's own Path
//! of Building on its LuaJIT (`lua51.dll`), without a window. Requests come one JSON object per line on stdin;
//! each answer is one line on stdout behind [`REPLY`], so stray console output can't be mistaken for one. PoB's
//! console goes to stderr, which Pover logs.
//!
//! A separate process because PoB can be slow, use a lot of memory or crash on a strange build: none of that
//! reaches the overlay, which just starts a new worker.

use std::ffi::{CString, c_char, c_int, c_void};
use std::io::{BufRead, Read, Write};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW, SetDllDirectoryW};
use windows::core::{HSTRING, PCSTR};

/// Starts every answer line.
pub const REPLY: &str = "\u{1e}pover ";

const HEADLESS: &str = include_str!("headless.lua");
const BRIDGE: &str = include_str!("bridge.lua");

const LUA_GLOBALSINDEX: c_int = -10002;
const LUA_MULTRET: c_int = -1;

type State = *mut c_void;
type CFunction = unsafe extern "C" fn(State) -> c_int;

/// The Lua C API functions the worker uses, from PoB's `lua51.dll`: one field per export, with its C signature.
macro_rules! lua_api {
    ($($field:ident = $name:literal: $ty:ty;)*) => {
        struct Api {
            $($field: $ty,)*
        }

        impl Api {
            fn load(dll: &Path) -> Result<Api, String> {
                let module = unsafe { LoadLibraryW(&HSTRING::from(dll.as_os_str())) }
                    .map_err(|e| format!("could not load {}: {e}", dll.display()))?;
                Ok(Api {
                    $($field: {
                        let f = unsafe { GetProcAddress(module, PCSTR(concat!($name, "\0").as_ptr())) }
                            .ok_or_else(|| format!("{} has no {}", dll.display(), $name))?;
                        // SAFETY: the export has the Lua 5.1 C API signature given for it.
                        unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(f) }
                    },)*
                })
            }
        }
    };
}

lua_api! {
    newstate = "luaL_newstate": unsafe extern "C" fn() -> State;
    openlibs = "luaL_openlibs": unsafe extern "C" fn(State);
    loadbuffer = "luaL_loadbuffer": unsafe extern "C" fn(State, *const c_char, usize, *const c_char) -> c_int;
    pcall = "lua_pcall": unsafe extern "C" fn(State, c_int, c_int, c_int) -> c_int;
    tolstring = "lua_tolstring": unsafe extern "C" fn(State, c_int, *mut usize) -> *const c_char;
    pushlstring = "lua_pushlstring": unsafe extern "C" fn(State, *const c_char, usize);
    pushnil = "lua_pushnil": unsafe extern "C" fn(State);
    pushnumber = "lua_pushnumber": unsafe extern "C" fn(State, f64);
    pushcclosure = "lua_pushcclosure": unsafe extern "C" fn(State, CFunction, c_int);
    setfield = "lua_setfield": unsafe extern "C" fn(State, c_int, *const c_char);
    getfield = "lua_getfield": unsafe extern "C" fn(State, c_int, *const c_char);
    gettop = "lua_gettop": unsafe extern "C" fn(State) -> c_int;
    settop = "lua_settop": unsafe extern "C" fn(State, c_int);
}

static API: OnceLock<Api> = OnceLock::new();
static START: OnceLock<Instant> = OnceLock::new();

fn api() -> &'static Api {
    API.get().expect("Lua API loaded")
}

/// The bytes of a Lua string on the stack (copied), or None if the value is not a string or number.
unsafe fn bytes(l: State, index: c_int) -> Option<Vec<u8>> {
    let mut len = 0usize;
    let ptr = unsafe { (api().tolstring)(l, index, &mut len) };
    if ptr.is_null() {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(ptr as *const u8, len) }.to_vec())
}

unsafe fn push_bytes(l: State, data: &[u8]) {
    unsafe { (api().pushlstring)(l, data.as_ptr() as *const c_char, data.len()) }
}

/// Pushes `nil, message` (what PoB's host functions return on failure).
unsafe fn fail(l: State, message: &str) -> c_int {
    unsafe {
        (api().pushnil)(l);
        push_bytes(l, message.as_bytes());
    }
    2
}

/// `Deflate(data)`: zlib-compressed data (build codes).
unsafe extern "C" fn deflate(l: State) -> c_int {
    let Some(data) = (unsafe { (api().gettop)(l) } >= 1).then(|| unsafe { bytes(l, 1) }).flatten() else {
        return unsafe { fail(l, "Deflate expects a string") };
    };
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    match encoder.write_all(&data).and_then(|_| encoder.finish()) {
        Ok(out) => {
            unsafe { push_bytes(l, &out) };
            1
        }
        Err(e) => unsafe { fail(l, &e.to_string()) },
    }
}

/// `Inflate(data)`: zlib or raw deflate data, uncompressed (build codes, timeless jewel tables).
unsafe extern "C" fn inflate(l: State) -> c_int {
    let Some(data) = (unsafe { (api().gettop)(l) } >= 1).then(|| unsafe { bytes(l, 1) }).flatten() else {
        return unsafe { fail(l, "Inflate expects a string") };
    };
    let mut out = Vec::new();
    let zlib = flate2::read::ZlibDecoder::new(&data[..]).read_to_end(&mut out);
    if zlib.is_err() {
        out.clear();
        if let Err(e) = flate2::read::DeflateDecoder::new(&data[..]).read_to_end(&mut out) {
            return unsafe { fail(l, &e.to_string()) };
        }
    }
    unsafe { push_bytes(l, &out) };
    1
}

/// `GetTime()`: milliseconds since the worker started.
unsafe extern "C" fn get_time(l: State) -> c_int {
    let ms = START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0;
    unsafe { (api().pushnumber)(l, ms.floor()) };
    1
}

struct Lua {
    l: State,
}

impl Lua {
    fn new(dll: &Path) -> Result<Lua, String> {
        let _ = API.set(Api::load(dll)?);
        START.get_or_init(Instant::now);
        let l = unsafe { (api().newstate)() };
        if l.is_null() {
            return Err("LuaJIT could not create a state".into());
        }
        unsafe { (api().openlibs)(l) };
        let lua = Lua { l };
        lua.function("Deflate", deflate);
        lua.function("Inflate", inflate);
        lua.function("GetTime", get_time);
        Ok(lua)
    }

    fn function(&self, name: &str, f: CFunction) {
        let name = CString::new(name).unwrap();
        unsafe {
            (api().pushcclosure)(self.l, f, 0);
            (api().setfield)(self.l, LUA_GLOBALSINDEX, name.as_ptr());
        }
    }

    fn set_string(&self, name: &str, value: &str) {
        let name = CString::new(name).unwrap();
        unsafe {
            push_bytes(self.l, value.as_bytes());
            (api().setfield)(self.l, LUA_GLOBALSINDEX, name.as_ptr());
        }
    }

    /// The error message on top of the stack, popped.
    fn error(&self) -> String {
        let text = unsafe { bytes(self.l, -1) }.map(|b| String::from_utf8_lossy(&b).into_owned());
        unsafe { (api().settop)(self.l, 0) };
        text.unwrap_or_else(|| "unknown Lua error".into())
    }

    /// Runs a chunk of Lua source.
    fn run(&self, code: &str, name: &str) -> Result<(), String> {
        let chunk = CString::new(format!("={name}")).unwrap();
        unsafe {
            if (api().loadbuffer)(self.l, code.as_ptr() as *const c_char, code.len(), chunk.as_ptr()) != 0 {
                return Err(self.error());
            }
            if (api().pcall)(self.l, 0, LUA_MULTRET, 0) != 0 {
                return Err(self.error());
            }
            (api().settop)(self.l, 0);
        }
        Ok(())
    }

    /// Calls the global function `name` with one string, returning its string result.
    fn call(&self, name: &str, arg: &str) -> Result<String, String> {
        let name = CString::new(name).unwrap();
        unsafe {
            (api().getfield)(self.l, LUA_GLOBALSINDEX, name.as_ptr());
            push_bytes(self.l, arg.as_bytes());
            if (api().pcall)(self.l, 1, 1, 0) != 0 {
                return Err(self.error());
            }
            let out = bytes(self.l, -1).map(|b| String::from_utf8_lossy(&b).into_owned());
            (api().settop)(self.l, 0);
            out.ok_or_else(|| "no answer".into())
        }
    }
}

fn reply(out: &mut impl Write, line: &str) {
    let _ = writeln!(out, "{REPLY}{line}");
    let _ = out.flush();
}

fn error_line(message: &str) -> String {
    serde_json::json!({ "id": 0, "ok": false, "error": message }).to_string()
}

/// Boots PoB and answers requests until stdin closes.
pub fn run(pob_dir: &Path, user_dir: Option<&Path>) -> i32 {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let lua = match boot(pob_dir, user_dir) {
        Ok(lua) => lua,
        Err(e) => {
            eprintln!("PoB worker could not start: {e}");
            reply(&mut out, &error_line(&e));
            return 1;
        }
    };
    // The first answer says PoB is ready (and which version).
    match lua.call("pover_handle", r#"{"id":0,"cmd":"ping"}"#) {
        Ok(line) => reply(&mut out, &line),
        Err(e) => {
            reply(&mut out, &error_line(&e));
            return 1;
        }
    }
    // Requests come through a reader thread, so a quiet moment can be told apart from a busy one.
    let (tx, lines) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut garbage = false;
    loop {
        let line = match lines.recv_timeout(COLLECT_AFTER) {
            Ok(line) => line,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // Quiet after some work: Lua's collector lets the heap grow to twice what is in use (a support
                // ranking leaves hundreds of MB of garbage). A full collection gives it back while nothing waits.
                if std::mem::take(&mut garbage) {
                    let _ = lua.run("collectgarbage('collect')", "gc");
                }
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        let answer = lua.call("pover_handle", &line).unwrap_or_else(|e| error_line(&e));
        reply(&mut out, &answer);
        garbage = true;
    }
    0
}

/// How long the worker waits with nothing to do before collecting Lua's garbage.
const COLLECT_AFTER: std::time::Duration = std::time::Duration::from_millis(1500);

fn boot(pob_dir: &Path, user_dir: Option<&Path>) -> Result<Lua, String> {
    // PoB loads its files and DLLs relative to its own folder; relative paths also spare LuaJIT the folder names
    // it can't open (it uses the ANSI file API).
    std::env::set_current_dir(pob_dir).map_err(|e| format!("{}: {e}", pob_dir.display()))?;
    unsafe { SetDllDirectoryW(&HSTRING::from(pob_dir.as_os_str())) }.map_err(|e| e.to_string())?;
    let lua = Lua::new(&pob_dir.join("lua51.dll"))?;
    let user = user_dir.map(|d| d.to_string_lossy().replace('\\', "/")).unwrap_or_default();
    lua.set_string("POVER_USER_PATH", &user);
    lua.run(HEADLESS, "headless.lua")?;
    lua.run(BRIDGE, "bridge.lua")?;
    Ok(lua)
}
