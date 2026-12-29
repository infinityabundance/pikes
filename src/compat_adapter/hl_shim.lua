-- Bounded Hyprland-Lua API recording shim for the Pikes external compatibility
-- adapter (runs under the pinned system Lua 5.5.1 process, never in the
-- authority). It evaluates an unmodified Omarchy Hyprland Lua config and emits
-- a bounded line protocol describing the declarative registrations it made.
--
-- Usage: lua hl_shim.lua CONFIG_PATH OUT_PATH
--
-- The shim is deliberately permissive about declarative registration (recording
-- every hl.* call) and distinct about host side effects by mode:
--   discovery/audit (default): io.popen returns nil without executing, os.execute
--     returns nil, write-mode io.open and os.remove are denied.
--   trusted live config (PIKES_LUA_CONFIG_MODE=trusted, set only by the
--     external adapter): read-mode io.popen runs the command bounded by a
--     timeout, output cap (first bytes returned, remainder drained), preserved
--     exit/signal/timeout completion status on handle:close(), and adapter
--     process-group cleanup; write-mode popen, os.execute, write-mode io.open
--     and os.remove remain denied.
-- Callbacks are recorded but not executed. Real Lua 5.5.1 evaluates the config;
-- only the host API objects are provided here.

local cfg_path = arg[1]
local out_path = arg[2]

local real_io_open = io.open
local real_io_popen = io.popen
local real_os_execute = os.execute
local real_os_remove = os.remove
local real_os_getenv = os.getenv
local real_dofile = dofile
local real_loadfile = loadfile
local real_require = require

local config_mode = real_os_getenv("PIKES_LUA_CONFIG_MODE") or "discovery"
local trusted_config = config_mode == "trusted"
local function env_number(name, default, min, max)
  local raw = real_os_getenv(name)
  local n = raw and tonumber(raw)
  if not n then
    return default
  end
  if n < min then
    return min
  elseif n > max then
    return max
  end
  return math.floor(n)
end
local POPEN_TIMEOUT_MS = env_number("PIKES_LUA_POPEN_TIMEOUT_MS", 1000, 100, 30000)
local POPEN_MAX_BYTES = env_number("PIKES_LUA_POPEN_MAX_BYTES", 65536, 64, 524288)
local POPEN_TMP = real_os_getenv("PIKES_LUA_WORK_DIR") or "/tmp"

local function shell_quote(value)
  return "'" .. tostring(value):gsub("'", "'\\''") .. "'"
end

local MAX_LINES = 3072
local MAX_FIELD = 512
local MAX_BINDS = 1024
local MAX_CONFIG_KEYS = 1024
local MAX_WORKSPACE_SLOTS = 10
local function workspace_slot(n)
  return n and n >= 1 and n <= MAX_WORKSPACE_SLOTS
end
local function special_name(v) if type(v) == "string" and #v > 0 and #v <= 32 and v:match("^[A-Za-z0-9_%-]+$") then return v end end

local lines = {}
local counts = {}
local config_values = {}
local WANTED_CONFIG = { "general.layout", "general.gaps_in", "general.gaps_out", "general.border_size", "general.col.active_border", "general.col.active_border.colors.1", "general.col.inactive_border" }
local WANTED_SET = {}
for _, key in ipairs(WANTED_CONFIG) do
  WANTED_SET[key] = true
end
local wanted_config = {}
local bind_count = 0
local line_overflow = false

local function esc(value)
  local s = tostring(value)
  if #s > MAX_FIELD then
    s = s:sub(1, MAX_FIELD)
  end
  s = s:gsub("\\", "\\\\")
  s = s:gsub("\t", "\\t")
  s = s:gsub("\r", "\\r")
  s = s:gsub("\n", "\\n")
  return s
end

local function bump(key)
  counts[key] = (counts[key] or 0) + 1
end

local function add_line(line)
  if #lines >= MAX_LINES then
    line_overflow = true
    return false
  end
  lines[#lines + 1] = line
  return true
end

local function rec(kind, ...)
  bump(kind)
  local parts = { "event", kind }
  for _, value in ipairs({ ... }) do
    parts[#parts + 1] = esc(value)
  end
  add_line(table.concat(parts, "\t"))
end

local function flatten(prefix, value, depth)
  if depth > 5 then
    add_line("config\t" .. esc(prefix) .. "\t<depth>")
    return
  end
  if type(value) == "table" then
    local keys = {}
    for key, nested_value in pairs(value) do
      keys[#keys + 1] = { text = tostring(key), value = nested_value }
    end
    table.sort(keys, function(a, b) return a.text < b.text end)
    for _, key in ipairs(keys) do
      local nested = prefix == "" and key.text or (prefix .. "." .. key.text)
      flatten(nested, key.value, depth + 1)
    end
  else
    local shown = value
    if type(value) == "function" then
      shown = "<function>"
    end
    add_line("config\t" .. esc(prefix) .. "\t" .. esc(type(value)) .. "\t" .. esc(shown))
    if WANTED_SET[prefix] then
      wanted_config[prefix] = shown
    end
  end
end

local function note_access(expr)
  bump("access")
  if (counts.access or 0) <= 128 then
    add_line("access\t" .. esc(expr))
  end
end

-- ---------------------------------------------------------------------------
-- Dispatch descriptors (hl.dsp.*)
-- ---------------------------------------------------------------------------
local dispatch_mt = {}
local function make_dispatch(kind, args)
  return setmetatable({ _kind = kind, _args = args }, dispatch_mt)
end
dispatch_mt.__tostring = function(self)
  return "HL.Dispatch(" .. tostring(self._kind) .. ")"
end

local function record_call(name)
  return function(...)
    bump("hl." .. name)
    return make_dispatch(name, { ... })
  end
end

local dsp_cache = {}
local dsp_sub_mt = {
  __index = function(sub, method)
    local full = sub._full .. "." .. tostring(method)
    local fn = function(...)
      bump("hl.dsp." .. full)
      return make_dispatch(full, { ... })
    end
    sub[method] = fn
    return fn
  end,
  __call = function(sub, ...)
    bump("hl.dsp." .. sub._full)
    return make_dispatch(sub._full, { ... })
  end,
  __tostring = function(sub)
    return "HL.DispatchNamespace(" .. sub._full .. ")"
  end,
}

local dsp = setmetatable({}, {
  __index = function(tbl, name)
    if name == "window" or name == "workspace" or name == "group" or name == "monitor"
        or name == "layer" or name == "seat" or name == "cursor" then
      local key = tostring(name)
      if dsp_cache[key] == nil then
        dsp_cache[key] = setmetatable({ _full = key }, dsp_sub_mt)
      end
      return dsp_cache[key]
    end
    local full = tostring(name)
    local fn = function(...)
      bump("hl.dsp." .. full)
      return make_dispatch(full, { ... })
    end
    tbl[name] = fn
    return fn
  end,
})

-- ---------------------------------------------------------------------------
-- hl API
-- ---------------------------------------------------------------------------
local hl = {}

local function valid_global_target(target)
  if type(target) ~= "string" or #target == 0 or #target > 257 then
    return false
  end
  local app_id, name = target:match("^([^:]+):(.+)$")
  if not app_id or not name or #app_id > 128 or #name > 128 then
    return false
  end
  for i = 1, #target do
    local b = target:byte(i)
    local ok = (b >= 48 and b <= 57) or (b >= 65 and b <= 90) or (b >= 97 and b <= 122)
      or b == 95 or b == 46 or b == 58 or b == 45
    if not ok then
      return false
    end
  end
  return true
end

local function classify_dispatch(dispatcher)
  if type(dispatcher) == "string" then
    return "exec", dispatcher
  end
  if type(dispatcher) == "function" then
    local o = rawget(_G, "o")
    if type(o) == "table" then
      local commands = o.bind_commands
      if type(commands) == "table" and type(commands[dispatcher]) == "string" then
        return "exec", commands[dispatcher]
      end
      local expressions = o.bind_expressions
      if type(expressions) == "table" and type(expressions[dispatcher]) == "string" then
        local expr = expressions[dispatcher]
        local slot = expr:match("^o%.workspaces%.focus%(%s*(%d+)%s*%)$")
        if slot then
          local n = tonumber(slot)
          if workspace_slot(n) then
            return "native", "switch_workspace:" .. tostring(n - 1)
          end
          return "unsupported", "workspace_slot_out_of_range:" .. tostring(n)
        end
        local moved, rest = expr:match("^o%.workspaces%.move_window%(%s*(%d+)%s*(.-)%)%s*$")
        if moved then
          local n = tonumber(moved)
          if workspace_slot(n) then
            local follow = true
            if rest ~= "" then
              local arg = rest:match("^,%s*(%w+)%s*$")
              if arg == "false" then
                follow = false
              elseif arg ~= "true" then
                return "unsupported", "callback_expression:" .. expr
              end
            end
            return "native", (follow and "move_focused_to_workspace_follow:"
              or "move_focused_to_workspace:") .. tostring(n - 1)
          end
          return "unsupported", "workspace_slot_out_of_range:" .. tostring(n)
        end
        return "unsupported", "callback_expression:" .. expr
      end
    end
    return "unsupported", "callback_lua"
  end
  if type(dispatcher) ~= "table" then
    return "unsupported", "dispatcher_type:" .. type(dispatcher)
  end
  local kind = dispatcher._kind
  local args = dispatcher._args or {}
  local arg = args[1]
  if kind == "exec_cmd" then
    if type(arg) == "string" then
      return "exec", arg
    end
    return "unsupported", "exec_cmd_non_string"
  end
  local directions = { l = "left", r = "right", u = "up", d = "down" }
  if kind == "workspace.toggle_special" then
    local name = special_name(arg)
    if name then return "native", "toggle_special:" .. name end
    return "unsupported", "toggle_special"
  end
  if kind == "focus" and type(arg) == "table" then
    if directions[arg.direction] then
      return "native", "focus_" .. directions[arg.direction]
    elseif arg.workspace ~= nil then
      local ws = tostring(arg.workspace)
      if ws == "m+1" then
        return "native", "workspace_rel:1"
      elseif ws == "m-1" then
        return "native", "workspace_rel:-1"
      elseif ws == "previous_per_monitor" then
        return "native", "previous_workspace"
      elseif ws:match("^%d+$") then
        local n = tonumber(ws)
        if workspace_slot(n) then
          return "native", "switch_workspace:" .. tostring(n - 1)
        end
      end
      return "unsupported", "focus_workspace:" .. ws
    elseif arg.window ~= nil then
      return "unsupported", "focus_window"
    elseif arg.monitor ~= nil then
      return "unsupported", "focus_monitor"
    end
    return "unsupported", "focus_args"
  end
  if kind == "layout" and arg == "togglesplit" then
    return "native", "toggle_split"
  end
  if kind == "window.swap" and type(arg) == "table" then
    if directions[arg.direction] then
      return "native", "swap_" .. directions[arg.direction]
    end
    return "unsupported", "window_swap:" .. tostring(arg.direction)
  end
  if kind == "window.move" and type(arg) == "table" then
    if arg.workspace ~= nil then
      local ws = tostring(arg.workspace)
      local n = ws:match("^%d+$") and tonumber(ws)
      local special = special_name(ws:match("^special:(.*)$"))
      if special or (n and workspace_slot(n)) then
        local follow = arg.follow
        if follow ~= nil and type(follow) ~= "boolean" then
          return "unsupported", "window_move_follow:" .. tostring(follow)
        end
        if follow == nil then follow = true end
        local base = special and "move_focused_to_special" or "move_focused_to_workspace"
        local target = special or tostring(n - 1)
        return "native", (follow and (base .. "_follow:") or (base .. ":")) .. target
      end
      return "unsupported", "window_move_workspace:" .. ws
    end
    return "unsupported", "window_move"
  end
  if kind == "window.resize" then
    if type(arg) == "table" and arg.relative == true and arg.window == nil and type(arg.x) == "number" and type(arg.y) == "number"
        and arg.x == math.floor(arg.x) and arg.y == math.floor(arg.y) and math.abs(arg.x) <= 1024 and math.abs(arg.y) <= 1024
        and (arg.x ~= 0 or arg.y ~= 0) then
      return "native", "resize:" .. tostring(math.floor(arg.x)) .. ":" .. tostring(math.floor(arg.y))
    end
    return "unsupported", "window_resize"
  end
  if kind == "window.cycle_next" then
    if type(arg) == "table" and arg.next == false then
      return "native", "focus_prev"
    end
    return "native", "focus_next"
  end
  if kind == "window.close" then
    if type(arg) == "table" and arg.window ~= nil then
      return "unsupported", "close_window"
    end
    return "native", "close"
  end
  if kind == "window.float" then
    if type(arg) == "table" and arg.action ~= nil and arg.action ~= "toggle" then
      return "unsupported", "window_float:" .. tostring(arg.action)
    end
    return "native", "float"
  end
  if kind == "window.fullscreen" then
    local mode = type(arg) == "table" and arg.mode or nil
    local action = type(arg) == "table" and arg.action or nil
    if (mode ~= nil and mode ~= "fullscreen" and mode ~= "maximized")
        or (action ~= nil and action ~= "toggle") then
      return "unsupported", "window_fullscreen:" .. tostring(mode or action)
    end
    if mode == "maximized" then
      return "native", "maximized"
    end
    return "native", "fullscreen"
  end
  if kind == "global" then
    if valid_global_target(arg) then
      return "global", arg
    end
    return "unsupported", "global:" .. tostring(arg)
  end
  return "unsupported", "dispatch:" .. tostring(kind)
end

function hl.bind(keys, dispatcher, options)
  bump("hl.bind")
  bind_count = bind_count + 1
  local opts_parts = {}
  local desc = ""
  local blocked = false
  if type(options) == "table" then
    local opt_keys = {}
    for key, value in pairs(options) do
      if key == "locked" or key == "repeating" then
        opt_keys[#opt_keys + 1] = tostring(key) .. (value and "=1" or "=0")
      else
        opt_keys[#opt_keys + 1] = tostring(key)
      end
      if key == "description" then
        desc = tostring(value)
      elseif key == "mouse" or key == "device" or key == "release" or key == "long_press"
          or key == "drag" or key == "click" or key == "non_consuming" then
        blocked = true
      end
    end
    table.sort(opt_keys)
    opts_parts = opt_keys
  end
  local class, payload = classify_dispatch(dispatcher)
  if blocked and class == "native" then
    class, payload = "unsupported", "options:" .. table.concat(opts_parts, ",")
  elseif blocked and class == "exec" then
    class, payload = "unsupported", "options:" .. table.concat(opts_parts, ",")
  elseif blocked and class == "global" then
    class, payload = "unsupported", "options:" .. table.concat(opts_parts, ",")
  end
  if bind_count <= MAX_BINDS then
    add_line("bind\t" .. esc(keys) .. "\t" .. esc(desc) .. "\t" .. esc(class) .. "\t"
      .. esc(payload) .. "\t" .. esc(table.concat(opts_parts, ",")))
  else
    line_overflow = true
  end
  local keybind = {
    _keys = keys,
    _enabled = true,
  }
  function keybind:set_enabled(value)
    self._enabled = value and true or false
    bump("hl.keybind.set_enabled")
  end
  keybind.set_enabled = keybind.set_enabled
  setmetatable(keybind, {
    __tostring = function(self)
      if self._expired then
        return "HL.Keybind(expired)"
      end
      return "HL.Keybind(" .. tostring(self._keys) .. ")"
    end,
  })
  return keybind
end

function hl.unbind(keys)
  bump("hl.unbind")
  rec("unbind", keys)
end

function hl.dispatch(obj)
  bump("hl.dispatch")
  local kind = type(obj) == "table" and obj._kind or type(obj)
  rec("dispatch", kind)
end

function hl.config(config)
  bump("hl.config")
  if type(config) ~= "table" then
    return
  end
  local before = #lines
  flatten("", config, 0)
  if #lines - before > MAX_CONFIG_KEYS then
    line_overflow = true
  end
  -- Keep a shallow scalar store for hl.get_config queries at load time.
  local function store(prefix, value, depth)
    if depth > 4 then
      return
    end
    if type(value) == "table" then
      for key, nested in pairs(value) do
        local name = prefix == "" and tostring(key) or (prefix .. "." .. tostring(key))
        store(name, nested, depth + 1)
      end
    elseif type(value) == "string" or type(value) == "number" or type(value) == "boolean" then
      config_values[prefix] = value
    end
  end
  store("", config, 0)
end

function hl.get_config(path)
  bump("hl.get_config")
  if type(path) ~= "string" then
    return nil
  end
  return config_values[path]
end

function hl.env(name, value)
  bump("hl.env")
  rec("env", name, value)
end

function hl.on(event, callback)
  bump("hl.on")
  rec("on", event, type(callback))
end

function hl.exec_cmd(command)
  bump("hl.exec_cmd")
  rec("exec_cmd", command)
end

function hl.monitor(spec)
  bump("hl.monitor")
  if type(spec) == "table" then
    rec("monitor", spec.output, spec.mode, spec.position, spec.scale, spec.disabled)
  end
end

function hl.gesture(spec)
  bump("hl.gesture")
  if type(spec) == "table" then
    rec("gesture", spec.fingers, spec.direction, spec.action)
  end
end

function hl.layer_rule(spec)
  bump("hl.layer_rule")
  if type(spec) == "table" then
    rec("layer_rule", spec.match and spec.match.namespace, spec.opacity)
  end
end

function hl.window_rule(spec)
  bump("hl.window_rule")
  if type(spec) == "table" then
    rec("window_rule", spec.match and spec.match.class, spec.workspace, spec.float)
  end
end

function hl.workspace_rule(spec)
  bump("hl.workspace_rule")
  if type(spec) == "table" then
    rec("workspace_rule", spec.workspace, spec.layout, spec.persistent)
  end
end

function hl.animation(spec)
  bump("hl.animation")
  if type(spec) == "table" then
    rec("animation", spec.leaf, spec.enabled)
  end
end

function hl.curve(name, spec)
  bump("hl.curve")
  rec("curve", name)
end

function hl.device(spec)
  bump("hl.device")
  if type(spec) == "table" then
    rec("device", spec.name, spec.enabled)
  end
end

function hl.timer(callback, options)
  bump("hl.timer")
  if type(options) == "table" then
    rec("timer", options.type, options.timeout, type(callback))
  else
    rec("timer", type(callback))
  end
end

function hl.exec_scheduled_prop_refresh_immediately()
  bump("hl.exec_scheduled_prop_refresh_immediately")
end

local plugin = {}
function plugin.load(name)
  bump("hl.plugin.load")
  rec("plugin_load", name)
  for _, field in ipairs({ "hyprbars", "hyprglass", "hyprexpo" }) do
    rawset(plugin, field, nil)
  end
end
hl.plugin = plugin

function hl.get_monitors()
  bump("hl.get_monitors")
  return {}
end

function hl.get_monitor(name)
  bump("hl.get_monitor")
  return nil
end

function hl.get_workspaces()
  bump("hl.get_workspaces")
  return {}
end

function hl.get_workspace(id)
  bump("hl.get_workspace")
  return nil
end

function hl.get_workspace_windows(workspace)
  bump("hl.get_workspace_windows")
  return {}
end

function hl.get_windows(filter)
  bump("hl.get_windows")
  return {}
end

function hl.get_window(id)
  bump("hl.get_window")
  return nil
end

function hl.get_active_window()
  bump("hl.get_active_window")
  return nil
end

function hl.get_active_monitor()
  bump("hl.get_active_monitor")
  return nil
end

function hl.get_active_workspace()
  bump("hl.get_active_workspace")
  return nil
end

hl.dsp = dsp

-- Unknown hl access is recorded and returns a permissive function/namespace so
-- the audit can report the exact gap instead of crashing config load.
setmetatable(hl, {
  __index = function(tbl, name)
    local key = tostring(name)
    note_access("hl." .. key)
    local full = "unknown." .. key
    local fn = function(...)
      bump("hl." .. key)
      return make_dispatch(full, { ... })
    end
    tbl[name] = fn
    return fn
  end,
})
rawset(_G, "hl", hl)

-- ---------------------------------------------------------------------------
-- Bounded host API: record and deny side effects.
-- ---------------------------------------------------------------------------
io.open = function(path, mode)
  mode = mode or "r"
  local want_write = mode:find("[wa+]") ~= nil
  rec("io.open", path, mode)
  if want_write then
    return nil
  end
  return real_io_open(path, mode)
end

io.popen = function(command, mode)
  local shown_mode = mode or "r"
  rec("io.popen", command, shown_mode)
  if not trusted_config then
    bump("io.popen_denied")
    return nil
  end
  if type(command) ~= "string" or #command == 0 or #command > 4096 then
    bump("io.popen_denied")
    return nil
  end
  if shown_mode ~= "r" then
    rec("io.popen_denied", command, shown_mode)
    return nil
  end
  -- Direct bounded subprocess: run under timeout (TERM, then bounded KILL),
  -- keep only the first POPEN_MAX_BYTES on the pipe while draining the rest,
  -- capture the command's status in a private temp file and exit with it.
  -- Shell status 128+N is re-raised as signal N so Lua handle:close() sees
  -- the same exit/signal/timeout completion status as a direct popen.
  local wrapped = "d=$(mktemp -d " .. shell_quote(POPEN_TMP .. "/popen.XXXXXX")
    .. ") || exit 125; trap 'rm -rf \"$d\"' EXIT; "
    .. "( timeout --foreground -s TERM -k 0.2 "
    .. string.format("%.3fs", POPEN_TIMEOUT_MS / 1000)
    .. " sh -c " .. shell_quote(command)
    .. "; rc=$?; printf '%s\\n' \"$rc\" > \"$d/rc\" )"
    .. " | { head -c " .. tostring(POPEN_MAX_BYTES) .. "; cat >/dev/null; }; "
    .. "rc=1; [ -f \"$d/rc\" ] && rc=$(cat \"$d/rc\"); rm -rf \"$d\"; "
    .. "if [ \"${rc:-1}\" -gt 128 ] && [ \"${rc:-1}\" -lt 193 ]; then "
    .. "kill -$((rc - 128)) $$; fi; exit \"${rc:-1}\""
  local handle, err = real_io_popen(wrapped, "r")
  if not handle then
    rec("io.popen_error", command, tostring(err))
    return nil
  end
  bump("io.popen_exec")
  return handle
end

os.execute = function(command)
  rec("os.execute", command)
  return nil
end

os.remove = function(path)
  rec("os.remove", path)
  return nil
end

os.getenv = function(name)
  rec("os.getenv", name)
  return real_os_getenv(name)
end

_G.dofile = function(path)
  rec("dofile", path)
  return real_dofile(path)
end

_G.loadfile = function(path, mode, env)
  rec("loadfile", path)
  return real_loadfile(path, mode, env)
end

_G.require = function(name)
  rec("require", name)
  return real_require(name)
end

-- Record top-level global writes (e.g. `o = {}` from helpers, Omarchy flags).
pcall(setmetatable, _G, {
  __newindex = function(tbl, key, value)
    if type(key) == "string" then
      bump("global.write")
      if (counts["global.write"] or 0) <= 64 then
        add_line("global\twrite\t" .. esc(key))
      end
    end
    rawset(tbl, key, value)
  end,
})

local ok, err
if type(cfg_path) ~= "string" or cfg_path == "" or type(out_path) ~= "string" or out_path == "" then
  ok = false
  err = "usage: lua hl_shim.lua CONFIG_PATH OUT_PATH"
else
  ok, err = pcall(real_dofile, cfg_path)
end

local out = {}
out[#out + 1] = "shim_version\t1"
out[#out + 1] = "lua_version\t" .. esc(_VERSION)
out[#out + 1] = "config\t" .. esc(cfg_path)
if ok then
  out[#out + 1] = "status\tok"
else
  out[#out + 1] = "status\terror"
  out[#out + 1] = "error\t" .. esc(err or "unknown")
end
out[#out + 1] = "records\t" .. tostring(#lines)
out[#out + 1] = "bind_calls\t" .. tostring(bind_count)
for _, key in ipairs(WANTED_CONFIG) do
  local value = wanted_config[key]
  if value ~= nil then
    out[#out + 1] = "cfgval\t" .. esc(key) .. "\t" .. esc(value)
  end
end
if line_overflow then
  out[#out + 1] = "overflow\t1"
end
local keys = {}
for key in pairs(counts) do
  keys[#keys + 1] = key
end
table.sort(keys)
for _, key in ipairs(keys) do
  out[#out + 1] = "count\t" .. esc(key) .. "\t" .. tostring(counts[key])
end
for _, line in ipairs(lines) do
  out[#out + 1] = line
end
local handle = real_io_open(out_path, "w")
if not handle then
  io.stderr:write("hl_shim: cannot write output\n")
  os.exit(2)
end
handle:write(table.concat(out, "\n"))
handle:write("\n")
handle:close()
