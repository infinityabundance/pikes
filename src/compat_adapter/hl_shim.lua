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
local serve_mode = arg[3] == "--serve"

local real_io_open = io.open
local real_io_popen = io.popen
local real_os_execute = os.execute
local real_os_remove = os.remove
local real_os_getenv = os.getenv
local real_dofile = dofile
local real_loadfile = loadfile
local real_require = require
local real_load = load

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
local MAX_RULE_FIELD = 1024
local MAX_BINDS = 1024
local MAX_CONFIG_KEYS = 1024
local MAX_WORKSPACE_SLOTS = 10
local MAX_CALLBACKS = 128
local MAX_EVENT_REGISTRATIONS = 128
local MAX_TIMERS = 32
local MAX_TIMER_MS = 60000
local MAX_RUNTIME_ACTIONS = 64
local EVENT_ALLOW = {
  ["window.open"] = true, ["window.destroy"] = true, ["window.move_to_workspace"] = true,
  ["window.update_rules"] = true, ["window.active"] = true, ["window.fullscreen"] = true,
  ["workspace.special_active"] = true, ["workspace.created"] = true,
  ["workspace.move_to_monitor"] = true, ["config.reloaded"] = true,
  ["hyprland.start"] = true, ["layer.opened"] = true, ["layer.closed"] = true,
  ["monitor.added"] = true, ["monitor.removed"] = true,
  ["monitor.layout_changed"] = true, ["monitor.focused"] = true,
}
local MAX_ENV_ENTRIES = 192
local MAX_ENV_NAME = 64
local MAX_ENV_VALUE = 512
local MAX_ENV_TOTAL = 16384
local env_values = {}
local env_count = 0
local env_bytes = 0
local callbacks = {}
local callback_count = 0
local callback_timer = {}
local timer_count = 0
local loaded = false
local in_callback = false
local runtime_action_count = 0
local anon_rule_seq = 0
local eval_active, eval_ok, eval_bad = false, false, false
local action_seq = 0
local active_tokens = {}
local event_callbacks = {}
local event_registration_count = 0
local state_loaded = false
local state_locked = false
local state_wm = false
local monitor = nil
local workspaces_by_id = {}
local workspace_by_name = {}
local workspace_list = {}
local special_list = {}
local current_windows = {}
local window_by_id = {}
local known_windows = {}
local active_window = nil
local function emit_runtime(line)
  if eval_active then
    if line:match("^rule\t") or line:match("^workspace_rule_") or line:match("^config_layout ")
        or line:match("^action ") or line:match("^timer ") or line:match("^on ") or line:match("^env\t") then
      eval_ok = true
    elseif line:match("^rule_rejected") or line:match("^runtime_ignored")
        or line:match("^runtime_config_ignored") or line:match("^action_rejected")
        or line:match("^timer_rejected") then
      eval_bad = true
    end
  end
  io.stdout:write(line, "\n")
  io.stdout:flush()
end

local function workspace_slot(n)
  return n and n >= 1 and n <= MAX_WORKSPACE_SLOTS
end
local function special_name(v) if type(v) == "string" and #v > 0 and #v <= 32 and v:match("^[A-Za-z0-9_%-]+$") then return v end end
local function usable_state()
  return state_loaded and state_wm and not state_locked
end
local function resolve_workspace(ref)
  if type(ref) == "number" then
    return workspaces_by_id[ref]
  end
  if type(ref) ~= "string" or #ref > 64 then
    return nil
  end
  if ref:match("^%-?%d+$") then
    return workspaces_by_id[tonumber(ref)]
  end
  return workspace_by_name[ref]
end

local lines = {}
local counts = {}
local config_values = {}
local WANTED_CONFIG = { "general.layout", "scrolling.column_width", "general.gaps_in", "general.gaps_out", "general.border_size", "general.col.active_border", "general.col.active_border.colors.1", "general.col.inactive_border", "general.resize_on_border", "general.extend_border_grab_area", "binds.drag_threshold" }
local WANTED_SET = {}
for _, key in ipairs(WANTED_CONFIG) do
  WANTED_SET[key] = true
end
local wanted_config = {}
local bind_count = 0
local line_overflow = false

local function esc_limit(value, limit)
  local s = tostring(value)
  if #s > limit then
    s = s:sub(1, limit)
  end
  s = s:gsub("\\", "\\\\")
  s = s:gsub("\t", "\\t")
  s = s:gsub("\r", "\\r")
  s = s:gsub("\n", "\\n")
  return s
end

local function esc(value)
  return esc_limit(value, MAX_FIELD)
end

local function esc_rule(value)
  return esc_limit(value, MAX_RULE_FIELD)
end

local function bump(key)
  counts[key] = (counts[key] or 0) + 1
end

local function to_hex(text)
  return (tostring(text):gsub(".", function(c)
    return string.format("%02x", string.byte(c))
  end))
end

local function valid_env_name(name)
  return type(name) == "string" and #name >= 1 and #name <= MAX_ENV_NAME
    and name:match("^[A-Za-z_][A-Za-z0-9_]*$") ~= nil
end

local function printable_text(value, max_bytes)
  if type(value) ~= "string" or #value > max_bytes then
    return false
  end
  for i = 1, #value do
    local b = value:byte(i)
    if b < 32 or b == 127 then
      return false
    end
  end
  return true
end

local function alloc_callback(fn)
  if type(fn) ~= "function" then
    return nil
  end
  if callback_count >= MAX_CALLBACKS then
    bump("callback_limit")
    return nil
  end
  callback_count = callback_count + 1
  callbacks[callback_count] = fn
  return callback_count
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
  local directions = { l = "left", r = "right", u = "up", d = "down" }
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
        local dir = expr:match('^o%.workspaces%.move_to_monitor%(%s*"([lrud])"%s*%)$')
        if dir then return "native", "move_to_monitor:" .. directions[dir] end
        dir = expr:match('^o%.workspaces%.move_window_to_monitor%(%s*"([lrud])"%s*%)$')
        if dir then return "native", "move_window_to_monitor:" .. directions[dir] end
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
    local id = alloc_callback(dispatcher)
    if id then
      return "callback", tostring(id)
    end
    return "unsupported", "callback_limit"
  end
  if type(dispatcher) ~= "table" then
    return "unsupported", "dispatcher_type:" .. type(dispatcher)
  end
  local kind = dispatcher._kind
  local args = dispatcher._args or {}
  local arg = args[1]
  if kind == "exec_cmd" then
    if args[2] ~= nil then
      return "unsupported", "exec_cmd_options"
    end
    if type(arg) == "string" then
      return "exec", arg
    end
    return "unsupported", "exec_cmd_non_string"
  end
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
      local fields = 0
      for _ in pairs(arg) do fields = fields + 1 end
      local monitor = tostring(arg.monitor)
      if args[2] == nil and fields == 1 and (monitor == "+1" or monitor == "-1") then
        return "native", monitor == "+1" and "focus_monitor_next" or "focus_monitor_prev"
      end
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
    local fields = {}
    for key in pairs(arg) do fields[#fields + 1] = key end
    if #fields == 1 and arg.out_of_group == true then
      return "native", "group_move_out"
    end
    if #fields == 1 and directions[arg.into_group] then
      return "native", "move_into_group:" .. directions[arg.into_group]
    end
    return "unsupported", "window_move"
  end
  if kind == "window.resize" then
    if next(args) == nil then
      return "native", "window_resize"
    end
    if type(arg) == "table" and args[2] == nil and arg.relative == true and arg.window == nil and type(arg.x) == "number" and type(arg.y) == "number"
        and arg.x == math.floor(arg.x) and arg.y == math.floor(arg.y) and math.abs(arg.x) <= 1024 and math.abs(arg.y) <= 1024
        and (arg.x ~= 0 or arg.y ~= 0) then
      return "native", "resize:" .. tostring(math.floor(arg.x)) .. ":" .. tostring(math.floor(arg.y))
    end
    return "unsupported", "window_resize"
  end
  if kind == "window.drag" then
    if next(args) == nil then
      return "native", "window_drag"
    end
    return "unsupported", "window_drag"
  end
  if kind == "window.bring_to_top" then
    if next(args) == nil then return "native", "alter_zorder_top" end
    return "unsupported", "bring_to_top"
  end
  if kind == "window.alter_zorder" then
    local fields = 0
    for _ in pairs(type(arg) == "table" and arg or {}) do fields = fields + 1 end
    if args[2] == nil and type(arg) == "table" and fields == 1 and (arg.mode == "top" or arg.mode == "bottom") then
      return "native", arg.mode == "top" and "alter_zorder_top" or "alter_zorder_bottom"
    end
    return "unsupported", "alter_zorder"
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
  if kind == "group.toggle" and next(args) == nil then
    return "native", "group_toggle"
  end
  if kind == "group.next" and next(args) == nil then
    return "native", "group_next"
  end
  if kind == "group.prev" and next(args) == nil then
    return "native", "group_prev"
  end
  if kind == "group.active" and args[2] == nil and type(arg) == "table" then
    local fields = 0
    for key in pairs(arg) do
      if key ~= "index" then
        return "unsupported", "group_active"
      end
      fields = fields + 1
    end
    local index = arg.index
    if fields == 1 and type(index) == "number" and index == math.floor(index)
        and index >= 1 and index <= 8 then
      return "native", "group_active:" .. tostring(index)
    end
    return "unsupported", "group_active"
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
      if key == "mouse" and value == true then
        opt_keys[#opt_keys + 1] = "mouse=1"
      elseif key == "locked" or key == "repeating" then
        opt_keys[#opt_keys + 1] = tostring(key) .. (value and "=1" or "=0")
      else
        opt_keys[#opt_keys + 1] = tostring(key)
      end
      if key == "description" then
        desc = tostring(value)
      elseif (key == "mouse" and value ~= true) or key == "device" or key == "release" or key == "long_press"
          or key == "drag" or key == "click" or key == "non_consuming" then
        blocked = true
      end
    end
    table.sort(opt_keys)
    opts_parts = opt_keys
  end
  local class, payload = classify_dispatch(dispatcher)
  if blocked and (class == "native" or class == "exec" or class == "global") then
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

local KEYCODES = { A = 30, C = 46, V = 47, X = 45 }
local MODS = { SHIFT = 1, CTRL = 4, ALT = 8, SUPER = 64 }
local function runtime_reject(reason)
  bump("runtime_action_rejected")
  emit_runtime("action_rejected reason=" .. tostring(reason))
end
local function dispatch_key_state(obj)
  local args = obj._args or {}
  local spec = args[1]
  if type(spec) ~= "table" then
    runtime_reject("shape")
    return
  end
  for field in pairs(spec) do
    if field ~= "mods" and field ~= "key" and field ~= "state" then
      runtime_reject("field")
      return
    end
  end
  if type(spec.mods) ~= "string" or #spec.mods == 0 or #spec.mods > 32 then
    runtime_reject("mods")
    return
  end
  local mask = 0
  local mod_count = 0
  for token in spec.mods:gmatch("%S+") do
    local bit_value = MODS[token]
    if not bit_value then
      runtime_reject("mod_token")
      return
    end
    if mask & bit_value ~= 0 then
      runtime_reject("mod_duplicate")
      return
    end
    mask = mask | bit_value
    mod_count = mod_count + 1
  end
  if mod_count == 0 or mask == 0 then
    runtime_reject("mods")
    return
  end
  if type(spec.key) ~= "string" then
    runtime_reject("key")
    return
  end
  local keycode = KEYCODES[spec.key]
  if not keycode then
    runtime_reject("key_token")
    return
  end
  local down
  if spec.state == "down" then
    down = true
  elseif spec.state == "up" then
    down = false
  else
    runtime_reject("state")
    return
  end
  if runtime_action_count >= MAX_RUNTIME_ACTIONS then
    runtime_reject("limit")
    return
  end
  local key_id = tostring(mask) .. ":" .. tostring(keycode)
  local token
  if down then
    if active_tokens[key_id] then
      runtime_reject("key_already_down")
      return
    end
    action_seq = action_seq + 1
    if action_seq > 0x7fffffff then
      action_seq = 1
    end
    token = action_seq
    active_tokens[key_id] = token
  else
    token = active_tokens[key_id]
    if not token then
      runtime_reject("key_not_down")
      return
    end
    active_tokens[key_id] = nil
  end
  runtime_action_count = runtime_action_count + 1
  emit_runtime(string.format("action key_state %d %d %d %s", token, mask, keycode, down and "down" or "up"))
end
local function emit_action(...)
  if runtime_action_count >= MAX_RUNTIME_ACTIONS then
    runtime_reject("limit")
    return
  end
  runtime_action_count = runtime_action_count + 1
  local parts = { "action" }
  for _, value in ipairs({ ... }) do
    parts[#parts + 1] = tostring(value)
  end
  emit_runtime(table.concat(parts, " "))
end
local function only_fields(tbl, allowed)
  for key in pairs(tbl) do
    if not allowed[key] then
      return false
    end
  end
  return true
end
local function int_field(value, lo, hi)
  if type(value) == "number" and value == math.floor(value) and value >= lo and value <= hi then
    return math.floor(value)
  end
  return nil
end
local function win_ref_token(ref)
  if ref == nil then
    return "-"
  end
  local addr
  if type(ref) == "string" then
    addr = ref:match("^address:(.+)$") or ref
  elseif type(ref) == "table" and type(ref.address) == "string" then
    addr = ref.address
  else
    return nil
  end
  addr = tostring(addr):gsub("^0[xX]", "")
  if #addr < 1 or #addr > 16 or not addr:match("^[0-9a-fA-F]+$") then
    return nil
  end
  return "address:0x" .. addr:lower()
end
local function dispatch_window(kind, arg)
  if type(arg) ~= "table" then
    runtime_reject("shape")
    return
  end
  local wref = win_ref_token(arg.window)
  if not wref then
    runtime_reject("window")
    return
  end
  if kind == "window.tag" then
    if not only_fields(arg, { tag = true, window = true }) then runtime_reject("field") return end
    local raw = arg.tag
    if type(raw) ~= "string" or #raw < 2 or #raw > 33 then runtime_reject("tag") return end
    local sign, name = raw:sub(1, 1), raw:sub(2)
    if (sign ~= "+" and sign ~= "-") or #name > 32 or not name:match("^[A-Za-z0-9_.%-%*]+$") then
      runtime_reject("tag")
      return
    end
    emit_action("window", "tag", wref, sign .. name)
  elseif kind == "window.center" then
    if not only_fields(arg, { window = true }) then runtime_reject("field") return end
    emit_action("window", "center", wref)
  elseif kind == "window.alter_zorder" then
    if not only_fields(arg, { mode = true, window = true }) then runtime_reject("field") return end
    local mode = arg.mode
    if mode ~= "top" and mode ~= "bottom" then runtime_reject("zorder") return end
    emit_action("window", "alter_zorder", wref, mode)
  elseif kind == "window.move" then
    if arg.workspace ~= nil then
      if not only_fields(arg, { workspace = true, window = true, follow = true }) then runtime_reject("field") return end
      local ws = arg.workspace
      if type(ws) == "number" then ws = tostring(ws) end
      if type(ws) ~= "string" or #ws < 1 or #ws > 40 then runtime_reject("workspace") return end
      local special = ws:match("^special:(.*)$")
      if special then
        if not special_name(special) then runtime_reject("workspace") return end
      else
        local n = ws:match("^%d+$") and tonumber(ws)
        if not workspace_slot(n) then runtime_reject("workspace") return end
        ws = tostring(n)
      end
      local follow = arg.follow
      if follow == nil then follow = true end
      if type(follow) ~= "boolean" then runtime_reject("follow") return end
      emit_action("window", "move_workspace", wref, ws, follow and "follow" or "nofollow")
    elseif arg.relative == true then
      if not only_fields(arg, { x = true, y = true, relative = true, window = true }) then runtime_reject("field") return end
      local dx, dy = int_field(arg.x, -1024, 1024), int_field(arg.y, -1024, 1024)
      if not dx or not dy then runtime_reject("move_rel") return end
      if dx ~= 0 or dy ~= 0 then
        emit_action("window", "move_rel", wref, dx, dy)
      end
    else
      if arg.relative ~= nil and arg.relative ~= false then runtime_reject("relative") return end
      if not only_fields(arg, { x = true, y = true, relative = true, window = true }) then runtime_reject("field") return end
      local x, y = int_field(arg.x, -16384, 16384), int_field(arg.y, -16384, 16384)
      if not x or not y then runtime_reject("xy") return end
      emit_action("window", "move_xy", wref, x, y)
    end
  elseif kind == "window.resize" then
    if arg.relative ~= nil and type(arg.relative) ~= "boolean" then runtime_reject("relative") return end
    if arg.relative == true then
      if not only_fields(arg, { x = true, y = true, relative = true, window = true }) then runtime_reject("field") return end
      local x, y = int_field(arg.x, -1024, 1024), int_field(arg.y, -1024, 1024)
      if not x or not y or (x == 0 and y == 0) then runtime_reject("resize") return end
      emit_action("window", "resize_rel", wref, x, y)
    else
      if not only_fields(arg, { x = true, y = true, relative = true, window = true }) then runtime_reject("field") return end
      local w, h = int_field(arg.x, 1, 16384), int_field(arg.y, 1, 16384)
      if not w or not h then runtime_reject("resize") return end
      emit_action("window", "resize_abs", wref, w, h)
    end
  elseif kind == "window.float" then
    if not only_fields(arg, { action = true, window = true }) then runtime_reject("field") return end
    local action = arg.action or "toggle"
    if action ~= "toggle" and action ~= "on" and action ~= "off" then runtime_reject("float") return end
    emit_action("window", "float", wref, action)
  elseif kind == "window.fullscreen" then
    if not only_fields(arg, { mode = true, action = true, window = true }) then runtime_reject("field") return end
    local mode, action = arg.mode or "fullscreen", arg.action or "toggle"
    if (mode ~= "fullscreen" and mode ~= "maximized")
        or (action ~= "toggle" and action ~= "set" and action ~= "unset")
        or (mode == "maximized" and action == "toggle") then
      runtime_reject("fullscreen")
      return
    end
    emit_action("window", "fullscreen", wref, mode, action)
  else
    runtime_reject("dispatch_kind")
  end
end
local function dispatch_focus(arg)
  if type(arg) ~= "table" then runtime_reject("shape") return end
  if arg.window ~= nil and arg.workspace == nil then
    if not only_fields(arg, { window = true }) then runtime_reject("field") return end
    local wref = win_ref_token(arg.window)
    if not wref or wref == "-" then runtime_reject("window") return end
    emit_action("focus_window", wref)
  elseif arg.workspace ~= nil and arg.window == nil then
    if not only_fields(arg, { workspace = true }) then runtime_reject("field") return end
    local ws = arg.workspace
    if type(ws) == "number" then ws = tostring(ws) end
    local n = type(ws) == "string" and ws:match("^%d+$") and tonumber(ws)
    if not workspace_slot(n) then runtime_reject("workspace") return end
    emit_action("focus_workspace", n)
  else
    runtime_reject("dispatch_kind")
  end
end
local function exec_cmd_size(value)
  if type(value) == "table" then
    if not only_fields(value, { [1] = true, [2] = true }) then return nil end
    local w, h = int_field(value[1], 1, 16384), int_field(value[2], 1, 16384)
    if w and h then return w .. "x" .. h end
    return nil
  end
  if type(value) ~= "string" then return nil end
  local w, h = value:match("^(%d+) (%d+)$")
  if not w or not h or (w:sub(1, 1) == "0" and #w > 1)
      or (h:sub(1, 1) == "0" and #h > 1) then
    return nil
  end
  local nw, nh = int_field(tonumber(w), 1, 16384), int_field(tonumber(h), 1, 16384)
  if not nw or not nh then return nil end
  return nw .. "x" .. nh
end
local function exec_cmd_workspace(value)
  if type(value) ~= "string" then return nil end
  local base, silent = value, "0"
  if #value > 7 and value:sub(-7) == " silent" then
    base, silent = value:sub(1, -8), "1"
  end
  if base:sub(1, 8) == "special:" then
    local name = special_name(base:sub(9))
    if not name then return nil end
    return "ws=special:" .. to_hex(name) .. ":" .. silent
  end
  if base:match("^%d+$") and not (#base > 1 and base:sub(1, 1) == "0") then
    local slot = tonumber(base)
    if workspace_slot(slot) then
      return "ws=slot:" .. tostring(slot) .. ":" .. silent
    end
  end
  return nil
end
local function exec_cmd_options(options)
  if options == nil then return nil, true end
  if type(options) ~= "table" then return nil, false end
  local allowed = { float = true, floating = true, no_initial_focus = true,
    size = true, workspace = true }
  if not only_fields(options, allowed) then return nil, false end
  if options.float ~= nil and options.floating ~= nil then return nil, false end
  local items = {}
  local float = options.float
  if float == nil then float = options.floating end
  if float ~= nil then
    if type(float) ~= "boolean" then return nil, false end
    items[#items + 1] = "float=" .. (float and "1" or "0")
  end
  if options.no_initial_focus ~= nil then
    if type(options.no_initial_focus) ~= "boolean" then return nil, false end
    items[#items + 1] = "nofocus=" .. (options.no_initial_focus and "1" or "0")
  end
  if options.size ~= nil then
    local size = exec_cmd_size(options.size)
    if not size then return nil, false end
    items[#items + 1] = "size=" .. size
  end
  if options.workspace ~= nil then
    local workspace = exec_cmd_workspace(options.workspace)
    if not workspace then return nil, false end
    items[#items + 1] = workspace
  end
  if #items == 0 then return nil, true end
  local spec = table.concat(items, ",")
  if #spec > 192 then return nil, false end
  return spec, true
end
local function emit_exec_command(command, options)
  local placement, ok = exec_cmd_options(options)
  if not ok then
    runtime_reject("exec_cmd_options")
    return
  end
  if type(command) ~= "string" or #command == 0 or #command > 1024
      or not printable_text(command, 1024) then
    runtime_reject("exec_cmd_invalid")
    return
  end
  bump("runtime_exec_cmd")
  if placement then
    emit_action("exec_cmd", to_hex(command), placement)
  else
    emit_action("exec_cmd", to_hex(command))
  end
end

function hl.dispatch(obj)
  bump("hl.dispatch")
  local kind = type(obj) == "table" and obj._kind or type(obj)
  if serve_mode and in_callback then
    if kind == "send_key_state" then
      dispatch_key_state(obj)
    elseif kind == "exec_cmd" then
      local args = obj._args or {}
      emit_exec_command(args[1], args[2])
    elseif kind == "focus" then
      dispatch_focus(obj._args and obj._args[1])
    elseif kind == "window.tag" or kind == "window.center" or kind == "window.move"
        or kind == "window.resize" or kind == "window.float" or kind == "window.fullscreen"
        or kind == "window.alter_zorder" then
      dispatch_window(kind, obj._args and obj._args[1])
    else
      runtime_reject("dispatch_kind")
    end
    return
  end
  rec("dispatch", kind)
end

function hl.config(config)
  bump("hl.config")
  if serve_mode and (in_callback or loaded) then
    if type(config) == "table" then
      local only, layout = true, nil
      for key, value in pairs(config) do
        if key ~= "general" or type(value) ~= "table" then
          only = false
        else
          for inner, v in pairs(value) do
            if inner ~= "layout" or (v ~= "dwindle" and v ~= "scrolling") then
              only = false
            else
              layout = v
            end
          end
        end
      end
      if only and layout then
        bump("runtime_config_layout")
        emit_runtime("config_layout " .. layout)
        return
      end
    end
    bump("runtime_config_ignored")
    emit_runtime("runtime_config_ignored")
    return
  end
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

local function record_env(name, value)
  if not valid_env_name(name) then
    bump("env_rejected")
    bump("env_rejected_name")
    return
  end
  if type(value) ~= "string" or not printable_text(value, MAX_ENV_VALUE) then
    bump("env_rejected")
    bump("env_rejected_value")
    return
  end
  local old = env_values[name]
  if old == nil and env_count >= MAX_ENV_ENTRIES then
    bump("env_rejected")
    bump("env_rejected_limit")
    return
  end
  local total = env_bytes - (old and #old or 0) + #name + #value
  if total > MAX_ENV_TOTAL then
    bump("env_rejected")
    bump("env_rejected_limit")
    return
  end
  if old == nil then
    env_count = env_count + 1
  end
  env_values[name] = value
  env_bytes = total
  bump("env_applied")
  local line = "env\t" .. name .. "\t" .. to_hex(value)
  if serve_mode and (in_callback or loaded) then
    emit_runtime(line)
  else
    add_line(line)
  end
end

function hl.env(name, value)
  bump("hl.env")
  rec("env", name, value)
  record_env(name, value)
end

function hl.on(event, callback)
  bump("hl.on")
  local runtime = serve_mode and loaded
  if runtime and not in_callback then
    runtime_reject("on_runtime")
    return
  end
  if type(event) == "string" and EVENT_ALLOW[event] and type(callback) == "function" then
    if event_registration_count >= MAX_EVENT_REGISTRATIONS then
      bump("event_limit")
    else
      local id = alloc_callback(callback)
      if id then
        local list = event_callbacks[event]
        if not list then list = {}; event_callbacks[event] = list end
        list[#list + 1] = id
        event_registration_count = event_registration_count + 1
        bump("event_registered")
        if runtime then
          emit_runtime(string.format("on %s %d", event, id))
        else
          add_line("on\t" .. esc(event) .. "\t" .. tostring(id))
        end
      end
    end
  elseif type(event) == "string" and not EVENT_ALLOW[event] then
    bump("event_deferred")
    bump("event_deferred_" .. event:gsub("[^%w]", "_"))
  else
    bump("event_invalid")
  end
  if not runtime then
    rec("on", event, type(callback))
  end
end

function hl.exec_cmd(command, options)
  bump("hl.exec_cmd")
  if serve_mode and (in_callback or loaded) then
    emit_exec_command(command, options)
    return
  end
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
  if type(spec) ~= "table" then
    return
  end
  local match = type(spec.match) == "table" and spec.match or {}
  local runtime = serve_mode and (in_callback or loaded)
  local function prop_reason(name)
    bump("window_rule_unsupported")
    bump("window_rule_unsupported_" .. name)
  end
  local function reject_rule(reason, prop)
    if runtime then
      bump("runtime_window_rule_rejected")
      emit_runtime("rule_rejected reason=" .. reason)
    elseif prop then
      prop_reason(prop)
    end
  end
  local name_v = ""
  if spec.name ~= nil then
    local valid_name = type(spec.name) == "string" and #spec.name >= 1 and #spec.name <= 64
      and spec.name:match("^[A-Za-z0-9_.%-]+$") ~= nil
    if not valid_name then
      reject_rule("name", "name")
      return
    end
    name_v = spec.name
  elseif runtime then
    anon_rule_seq = anon_rule_seq % 0x7fffffff + 1
    name_v = "@anon:" .. tostring(anon_rule_seq)
  end
  local enabled_v = ""
  if spec.enabled ~= nil then
    if type(spec.enabled) ~= "boolean" then
      reject_rule("enabled", "enabled")
      return
    end
    enabled_v = spec.enabled and "1" or "0"
    if not spec.enabled and name_v == "" then
      reject_rule("enabled", "enabled")
      return
    end
  end
  local bad_match = false
  for key in pairs(match) do
    if key ~= "class" and key ~= "title" and key ~= "initial_title" and key ~= "tag"
        and key ~= "workspace" and key ~= "modal" then
      prop_reason("match_" .. tostring(key):gsub("[^%w_]", "_"))
      bad_match = true
    end
  end
  local match_workspace_v, match_modal_v = "", ""
  if match.workspace ~= nil then
    local raw = match.workspace
    if type(raw) == "number" and math.tointeger(raw) then raw = tostring(raw) end
    if type(raw) == "string" and #raw <= 32 then
      local from, to = raw:match("^r%[([1-9]%d?)-([1-9]%d?)%]$")
      if from then
        from, to = tonumber(from), tonumber(to)
        if from <= to and to <= MAX_WORKSPACE_SLOTS then
          match_workspace_v = raw
        end
      elseif raw:match("^[1-9]%d?$") and tonumber(raw) <= MAX_WORKSPACE_SLOTS then
        match_workspace_v = raw
      end
    end
    if match_workspace_v == "" then
      prop_reason("match_workspace")
      bad_match = true
    end
  end
  if match.modal ~= nil then
    if type(match.modal) == "boolean" then
      match_modal_v = match.modal and "1" or "0"
    else
      prop_reason("match_modal")
      bad_match = true
    end
  end
  if bad_match then
    reject_rule("match", nil)
    return
  end
  local function text(value)
    if type(value) == "string" and #value <= 1024 then
      return value
    end
    return ""
  end
  local unsupported = 0
  local function reject(detail)
    unsupported = unsupported + 1
    prop_reason(detail)
  end
  local function bool_value(value, name)
    if type(value) == "boolean" then
      return value and "1" or "0"
    end
    reject(name)
    return ""
  end
  local function int_value(value, min, max)
    local n = type(value) == "number" and math.tointeger(value) or nil
    if n ~= nil and n >= min and n <= max then
      return n
    end
    return nil
  end
  local function expr_value(value)
    if type(value) ~= "string" or #value == 0 or #value > 64 then
      return nil
    end
    for i = 1, #value do
      local b = value:byte(i)
      local ok = (b >= 48 and b <= 57) or (b >= 65 and b <= 90) or (b >= 97 and b <= 122)
        or b == 95 or b == 46 or b == 43 or b == 45 or b == 42 or b == 47 or b == 40 or b == 41 or b == 44 or b == 32
      if not ok then
        return nil
      end
    end
    return value
  end
  local function opacity_value(value)
    if type(value) ~= "string" or #value == 0 or #value > 64 then return nil end
    local parts = {}
    for token in value:gmatch("%S+") do parts[#parts + 1] = token end
    if #parts < 2 or #parts > 4 then return nil end
    local numbers, prev_number = 0, false
    for _, token in ipairs(parts) do
      if token == "override" then
        if not prev_number then return nil end
        prev_number = false
      else
        if numbers >= 2 or not (token:match("^%d%d?$") or token:match("^%d%d?%.%d%d?%d?$")) then return nil end
        local n = tonumber(token)
        if not n or n < 0 or n > 1 then return nil end
        numbers = numbers + 1
        prev_number = true
      end
    end
    if numbers ~= 2 then return nil end
    return table.concat(parts, " ")
  end
  local function idle_value(value)
    if type(value) == "string" and (value == "none" or value == "always"
        or value == "focus" or value == "fullscreen") then
      return value
    end
    reject("idle_inhibit")
    return ""
  end
  local float_v, center_v, full_v, max_v, nofocus_v, pin_v = "", "", "", "", "", ""
  local size_v, move_v, border_v, tile_v, opacity_v = "", "", "", "", ""
  local size_expr_v, move_expr_v = "", ""
  local size_raw_v, move_raw_v = "", ""
  local nofollow_v, nodim_v, idle_v, keepaspect_v, noshare_v = "", "", "", "", ""
  local ext_used = false
  local tag_v = text(spec.tag)
  if spec.tag ~= nil and type(spec.tag) ~= "string" then
    reject("tag")
  end
  for key, value in pairs(spec) do
    if key ~= "match" and key ~= "tag" and key ~= "name" and key ~= "enabled" then
      if key == "float" then
        float_v = bool_value(value, "float")
      elseif key == "center" then
        center_v = bool_value(value, "center")
      elseif key == "fullscreen" then
        full_v = bool_value(value, "fullscreen")
      elseif key == "maximize" then
        max_v = bool_value(value, "maximize")
      elseif key == "no_initial_focus" then
        nofocus_v = bool_value(value, "no_initial_focus")
      elseif key == "pin" then
        pin_v = bool_value(value, "pin")
      elseif key == "no_follow_mouse" then
        ext_used = true
        nofollow_v = bool_value(value, "no_follow_mouse")
      elseif key == "no_dim" then
        ext_used = true
        nodim_v = bool_value(value, "no_dim")
      elseif key == "idle_inhibit" then
        ext_used = true
        idle_v = idle_value(value)
      elseif key == "keep_aspect_ratio" then
        ext_used = true
        keepaspect_v = bool_value(value, "keep_aspect_ratio")
      elseif key == "no_screen_share" then
        ext_used = true
        noshare_v = bool_value(value, "no_screen_share")
      elseif key == "opacity" then
        local parsed = opacity_value(value)
        if parsed ~= nil then
          opacity_v = parsed
        else
          reject("opacity")
        end
      elseif key == "tile" then
        if value == true then
          tile_v = "1"
        else
          reject("tile")
        end
      elseif key == "border_size" then
        local n = int_value(value, 0, 20)
        if n ~= nil then
          border_v = string.format("%d", n)
        else
          reject("border_size")
        end
      elseif key == "size" or key == "move" then
        local is_size = key == "size"
        local lo, hi = is_size and 1 or -16384, is_size and 4096 or 16384
        if type(value) == "string" then
          local pair_raw = nil
          if #value >= 1 and #value <= 128 then
            local parts = {}
            for token in value:gmatch("%S+") do parts[#parts + 1] = token end
            if #parts == 2 and expr_value(parts[1]) ~= nil and expr_value(parts[2]) ~= nil then
              pair_raw = parts[1] .. " " .. parts[2]
            end
          end
          if pair_raw == nil then
            reject(key .. "_expression")
          elseif is_size then
            size_raw_v = pair_raw
          else
            move_raw_v = pair_raw
          end
        elseif type(value) == "table" and #value == 2 then
          local a, b = int_value(value[1], lo, hi), int_value(value[2], lo, hi)
          if a ~= nil and b ~= nil then
            local field = string.format("%dx%d", a, b)
            if is_size then
              size_v = field
            else
              move_v = field
            end
          else
            local ea = a ~= nil and string.format("%d", a) or expr_value(value[1])
            local eb = b ~= nil and string.format("%d", b) or expr_value(value[2])
            if ea ~= nil and eb ~= nil then
              if is_size then
                size_expr_v = ea .. "|" .. eb
              else
                move_expr_v = ea .. "|" .. eb
              end
            elseif type(value[1]) == "string" or type(value[2]) == "string" then
              reject(key .. "_expression")
            else
              reject(key .. "_invalid")
            end
          end
        else
          reject(key .. "_invalid")
        end
      else
        reject(tostring(key):gsub("[^%w_]", "_"))
      end
    end
  end
  local fields = {
    "rule",
    esc_rule(text(match.class)),
    esc_rule(text(match.title)),
    esc_rule(text(match.initial_title)),
    esc_rule(text(match.tag)),
    esc_rule(tag_v),
    float_v,
    center_v,
    size_v,
    move_v,
    full_v,
    max_v,
    border_v,
    nofocus_v,
    tile_v,
    tostring(unsupported),
    opacity_v,
    esc_rule(size_expr_v),
    esc_rule(move_expr_v),
    esc_rule(pin_v),
    esc_rule(name_v),
    enabled_v,
    esc_rule(match_workspace_v),
    match_modal_v,
    esc_rule(size_raw_v),
    esc_rule(move_raw_v),
  }
  if ext_used then
    fields[#fields + 1] = esc_rule(nofollow_v)
    fields[#fields + 1] = esc_rule(nodim_v)
    fields[#fields + 1] = esc_rule(idle_v)
    fields[#fields + 1] = esc_rule(keepaspect_v)
    fields[#fields + 1] = esc_rule(noshare_v)
  end
  local line = table.concat(fields, "\t")
  if runtime then
    if unsupported > 0 then reject_rule("shape", nil) return end
    if #line > 4096 then reject_rule("large", nil) return end
    bump("runtime_window_rule")
    emit_runtime(line)
    local handle = { _enabled = enabled_v ~= "0" }
    local function set_enabled(a, b)
      if a == handle then a = b end
      if type(a) ~= "boolean" then return end
      handle._enabled = a
      fields[22] = a and "1" or "0"
      emit_runtime(table.concat(fields, "\t"))
    end
    local function is_enabled() return handle._enabled end
    handle.set_enabled = set_enabled
    handle.is_enabled = is_enabled
    return handle
  end
  add_line(line)
end

function hl.workspace_rule(spec)
  bump("hl.workspace_rule")
  if serve_mode and (in_callback or loaded) then
    if in_callback and type(spec) == "table" then
      local field_count, other = 0, false
      for key in pairs(spec) do
        field_count = field_count + 1
        if key ~= "workspace" and key ~= "layout" then other = true end
      end
      local ws = spec.workspace
      if not other and field_count == 2 and type(ws) == "string" and #ws <= 2
          and ws:match("^[1-9]%d*$")
          and (spec.layout == "dwindle" or spec.layout == "scrolling") then
        local n = tonumber(ws)
        if n and n >= 1 and n <= MAX_WORKSPACE_SLOTS then
          bump("runtime_workspace_rule_" .. spec.layout)
          emit_runtime("workspace_rule_" .. spec.layout .. " " .. ws)
          return
        end
      end
    end
    bump("runtime_workspace_rule_ignored")
    emit_runtime("runtime_ignored kind=workspace_rule")
    return
  end
  if type(spec) == "table" then
    rec("workspace_rule", spec.workspace, spec.layout, spec.persistent)
    local ws, layout = spec.workspace, spec.layout
    if type(ws) == "string" and #ws <= 2 and ws:match("^[1-9]%d*$")
        and tonumber(ws) <= MAX_WORKSPACE_SLOTS
        and (layout == "dwindle" or layout == "scrolling") then
      add_line("workspace_layout\t" .. ws .. "\t" .. layout)
    end
  end
end

function hl.animation(spec)
  bump("hl.animation")
  if serve_mode and (in_callback or loaded) then
    bump("runtime_animation_ignored")
    emit_runtime("runtime_ignored kind=animation")
    return
  end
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
  if type(callback) ~= "function" or type(options) ~= "table" then
    bump("timer_rejected")
    emit_runtime("timer_rejected reason=shape")
    return
  end
  local timeout = options.timeout
  if type(timeout) ~= "number" or timeout ~= math.floor(timeout)
      or timeout < 1 or timeout > MAX_TIMER_MS then
    bump("timer_rejected")
    emit_runtime("timer_rejected reason=timeout")
    return
  end
  local kind = options.type == nil and "oneshot" or tostring(options.type)
  if kind == "repeating" then
    kind = "repeat"
  end
  if kind ~= "oneshot" and kind ~= "repeat" then
    bump("timer_rejected")
    emit_runtime("timer_rejected reason=type")
    return
  end
  if timer_count >= MAX_TIMERS then
    bump("timer_rejected")
    emit_runtime("timer_rejected reason=limit")
    return
  end
  local id = alloc_callback(callback)
  if not id then
    bump("timer_rejected")
    emit_runtime("timer_rejected reason=callback_limit")
    return
  end
  timer_count = timer_count + 1
  callback_timer[id] = kind
  if loaded and serve_mode then
    emit_runtime(string.format("timer %d %d %s", id, timeout, kind))
  else
    add_line(string.format("timer\t%d\t%d\t%s", id, timeout, kind))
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
  if not usable_state() or not monitor then
    return {}
  end
  return { monitor }
end

function hl.get_monitor(name)
  bump("hl.get_monitor")
  if not usable_state() or not monitor then
    return nil
  end
  if name == nil or name == monitor.name or (type(name) == "table" and name.name == monitor.name) then
    return monitor
  end
  return nil
end

function hl.get_workspaces()
  bump("hl.get_workspaces")
  if not usable_state() then
    return {}
  end
  local out = {}
  for _, workspace in ipairs(workspace_list) do
    if workspace.active or workspace.windows > 0 then
      out[#out + 1] = workspace
    end
  end
  for _, workspace in ipairs(special_list) do
    if workspace.active or workspace.windows > 0 then
      out[#out + 1] = workspace
    end
  end
  return out
end

function hl.get_workspace(id)
  bump("hl.get_workspace")
  if not usable_state() then
    return nil
  end
  return resolve_workspace(id)
end

function hl.get_workspace_windows(workspace)
  bump("hl.get_workspace_windows")
  if not usable_state() then
    return {}
  end
  local target = resolve_workspace(workspace)
  if not target then
    return {}
  end
  local out = {}
  for _, window in ipairs(current_windows) do
    if window.workspace and window.workspace.id == target.id then
      out[#out + 1] = window
    end
  end
  return out
end

function hl.get_windows(filter)
  bump("hl.get_windows")
  if not usable_state() then
    return {}
  end
  local want_tag, want_class, want_title = nil, nil, nil
  if filter ~= nil then
    if type(filter) ~= "table" then
      bump("query_filter_unsupported")
      return {}
    end
    for key, value in pairs(filter) do
      if key == "tag" and type(value) == "string" then
        want_tag = value
      elseif key == "class" and type(value) == "string" then
        want_class = value
      elseif key == "title" and type(value) == "string" then
        want_title = value
      else
        bump("query_filter_unsupported")
        return {}
      end
    end
  end
  local out = {}
  for _, window in ipairs(current_windows) do
    local ok = true
    if want_tag then
      local found = false
      for _, tag in ipairs(window.tags or {}) do
        if tag == want_tag or tag == want_tag .. "*" then
          found = true
          break
        end
      end
      if not found then
        ok = false
      end
    end
    if ok and want_class and window.class ~= want_class then ok = false end
    if ok and want_title and window.title ~= want_title then ok = false end
    if ok then
      out[#out + 1] = window
    end
  end
  return out
end

function hl.get_window(id)
  bump("hl.get_window")
  if not usable_state() then
    return nil
  end
  if type(id) == "number" then
    return window_by_id[id]
  end
  if type(id) ~= "string" then
    return nil
  end
  local hex = id:match("^address:(.+)$") or id
  hex = hex:gsub("^0[xX]", "")
  if #hex < 1 or #hex > 16 or not hex:match("^[0-9a-fA-F]+$") then
    return nil
  end
  local target = tonumber(hex, 16)
  if not target then
    return nil
  end
  return window_by_id[target]
end

function hl.get_active_window()
  bump("hl.get_active_window")
  if not usable_state() then
    return nil
  end
  return active_window
end

function hl.get_active_monitor()
  bump("hl.get_active_monitor")
  if not usable_state() then
    return nil
  end
  return monitor
end

function hl.get_active_workspace()
  bump("hl.get_active_workspace")
  if not usable_state() or not monitor then
    return nil
  end
  return monitor.active_workspace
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

local function from_hex(text)
  if type(text) ~= "string" or #text % 2 ~= 0 or #text > 4096 then
    return ""
  end
  return (text:gsub("%x%x", function(pair)
    return string.char(tonumber(pair, 16))
  end))
end

local function split_char(text, sep)
  local out = {}
  local start = 1
  while true do
    local at = text:find(sep, start, true)
    if not at then
      out[#out + 1] = text:sub(start)
      break
    end
    out[#out + 1] = text:sub(start, at - 1)
    start = at + 1
    if #out > 128 then
      break
    end
  end
  return out
end

local function payload_fields(payload)
  local fields = {}
  for token in tostring(payload or ""):gmatch("%S+") do
    local key, value = token:match("^([%w_]+)=(.*)$")
    if key then
      fields[key] = value
    end
  end
  return fields
end

local function reset_state(locked, wm)
  current_windows = {}
  window_by_id = {}
  active_window = nil
  monitor = nil
  workspaces_by_id = {}
  workspace_by_name = {}
  workspace_list = {}
  special_list = {}
  state_locked = locked
  state_wm = wm
  state_loaded = true
end

local function set_state(payload)
  reset_state(false, false)
  if type(payload) ~= "string" or payload == "" or payload == "-" or payload:sub(1, 2) ~= "2\t" then
    return
  end
  local sec = split_char(payload, "\t")
  if #sec < 8 then
    return
  end
  local active_id = sec[2]
  state_locked = sec[3] == "1"
  state_wm = sec[4] == "1"
  local mf = split_char(sec[5], ",")
  if #mf >= 9 then
    local name = from_hex(mf[1])
    local width, height = tonumber(mf[2]) or 0, tonumber(mf[3]) or 0
    local scale = tonumber(mf[4]) or 1
    if scale <= 0 then scale = 1 end
    local ux, uy = tonumber(mf[5]) or 0, tonumber(mf[6]) or 0
    local uw, uh = tonumber(mf[7]) or 0, tonumber(mf[8]) or 0
    monitor = {
      id = 0, name = name, description = name, x = 0, y = 0,
      width = width, height = height, scale = scale, transform = 0,
      refreshRate = 60, refresh_rate = 60, focused = true, is_mirror = false,
      reserved = {
        top = uy, left = ux,
        right = math.max(0, width - (ux + uw)),
        bottom = math.max(0, height - (uy + uh)),
      },
    }
  end
  for _, record in ipairs(split_char(sec[6], ";")) do
    local f = split_char(record, ",")
    local id = #f >= 4 and tonumber(f[1]) or nil
    if id then
      local windows_n = tonumber(f[2]) or 0
      local active = f[3] == "1"
      local ws = {
        id = id, name = tostring(id), windows = windows_n,
        is_empty = windows_n == 0, empty = windows_n == 0,
        visible = f[4] == "1", active = active, focused = active,
        special = false, monitor = monitor,
      }
      workspaces_by_id[id] = ws
      workspace_by_name[ws.name] = ws
      workspace_list[#workspace_list + 1] = ws
    end
  end
  for _, record in ipairs(split_char(sec[7], ";")) do
    local f = split_char(record, ",")
    local id = #f >= 6 and tonumber(f[2]) or nil
    local name = #f >= 6 and from_hex(f[3]) or ""
    if id and name ~= "" then
      local windows_n = tonumber(f[4]) or 0
      local active = f[5] == "1"
      local ws = {
        id = id, name = name, windows = windows_n,
        is_empty = windows_n == 0, empty = windows_n == 0,
        visible = f[6] == "1", active = active, focused = active,
        special = true, monitor = monitor,
      }
      workspaces_by_id[id] = ws
      workspace_by_name[name] = ws
      special_list[#special_list + 1] = ws
    end
  end
  local current_id = tonumber(mf[9])
  if monitor then
    monitor.active_workspace = current_id and workspaces_by_id[current_id] or nil
    local special = nil
    for _, ws in ipairs(special_list) do
      if ws.active then
        special = ws
        break
      end
    end
    monitor.special_workspace = special
  end
  for _, record in ipairs(split_char(sec[8], ";")) do
    local f = split_char(record, ",")
    local id = #f >= 14 and tonumber(f[1]) or nil
    if id then
      local tags = {}
      local tags_text = from_hex(f[14])
      if tags_text ~= "" then
        for _, tag in ipairs(split_char(tags_text, ",")) do
          if tag ~= "" then
            tags[#tags + 1] = tag
          end
        end
      end
      local wsid = tonumber(f[5]) or 0
      local wsname = from_hex(f[6])
      local ws = workspace_by_name[wsname] or workspaces_by_id[wsid]
      if not ws then
        ws = {
          id = wsid, name = wsname, windows = 0,
          is_empty = true, empty = true, visible = false, active = false,
          special = wsid < 0, monitor = monitor,
        }
      end
      local window = {
        id = id,
        address = f[2],
        title = from_hex(f[4]),
        workspace = ws,
        at = { x = tonumber(f[7]) or 0, y = tonumber(f[8]) or 0 },
        size = { x = tonumber(f[9]) or 0, y = tonumber(f[10]) or 0 },
        floating = f[11] == "1",
        fullscreen = tonumber(f[12]) or 0,
        pinned = f[13] == "1",
        tags = tags,
        pid = 0,
        monitor = monitor,
        visible = (#f < 15) or f[15] == "1",
      }
      window["class"] = from_hex(f[3])
      current_windows[#current_windows + 1] = window
      window_by_id[id] = window
      known_windows[id] = window
    end
  end
  if active_id ~= "-" then
    active_window = window_by_id[tonumber(active_id) or -1]
  end
  local known_count = 0
  for _ in pairs(known_windows) do
    known_count = known_count + 1
  end
  if known_count > 128 then
    known_windows = {}
    for key, value in pairs(window_by_id) do
      known_windows[key] = value
    end
  end
end

local function workspace_from_payload(fields)
  local raw = fields.ws
  if raw == nil or raw == "-" then
    return nil
  end
  local id = tonumber(raw)
  if not id then
    return nil
  end
  return workspaces_by_id[id]
end

local function event_args(event, payload)
  if not usable_state() then
    return nil, nil
  end
  local f = payload_fields(payload)
  if event == "hyprland.start" or event == "monitor.layout_changed" then
    return nil, nil
  elseif event == "layer.opened" or event == "layer.closed" then
    local namespace = from_hex(f.ns or "")
    if namespace == "" then
      return nil, nil
    end
    return { namespace = namespace, key = from_hex(f.key or "") }, nil
  elseif event == "monitor.added" or event == "monitor.focused" then
    return monitor, nil
  elseif event == "monitor.removed" then
    local name = from_hex(f.name or "")
    if name ~= "" then
      return { name = name, description = name }, nil
    end
    return monitor, nil
  elseif event == "workspace.move_to_monitor" then
    return workspace_from_payload(f), (f.mon == "1" and monitor or nil)
  elseif event == "window.move_to_workspace" then
    local id = tonumber(f.win or "")
    return (id and (window_by_id[id] or known_windows[id])) or nil, workspace_from_payload(f)
  elseif event == "workspace.created" then
    return workspace_from_payload(f), nil
  elseif event == "workspace.special_active" then
    return workspace_from_payload(f), (f.mon == "1" and monitor or nil)
  elseif event == "config.reloaded" then
    return nil, nil
  else
    local id = tonumber(f.win or "")
    if not id then
      return nil, nil
    end
    return window_by_id[id] or known_windows[id], nil
  end
end

local function registered_event(event, id)
  local list = event_callbacks[event]
  if not list then
    return false
  end
  for _, value in ipairs(list) do
    if value == id then
      return true
    end
  end
  return false
end

local function run_callback(id, arg1, arg2)
  runtime_action_count = 0
  in_callback = true
  local fn = callbacks[id]
  if type(fn) ~= "function" then
    in_callback = false
    emit_runtime("done " .. tostring(id) .. " missing")
    return
  end
  local kind = callback_timer[id]
  if kind == "oneshot" then
    callback_timer[id] = nil
    if timer_count > 0 then
      timer_count = timer_count - 1
    end
  end
  local ok_callback = pcall(fn, arg1, arg2)
  in_callback = false
  emit_runtime("done " .. tostring(id) .. (ok_callback and " ok" or " error"))
end

local function run_event(event, id, payload)
  if not EVENT_ALLOW[event] or not registered_event(event, id) then
    emit_runtime("done " .. tostring(id) .. " missing")
    return
  end
  local a, b = event_args(event, payload)
  run_callback(id, a, b)
end

local workspace_mode_fn = nil
local ok, err
if type(cfg_path) ~= "string" or cfg_path == "" or type(out_path) ~= "string" or out_path == "" then
  ok = false
  err = "usage: lua hl_shim.lua CONFIG_PATH OUT_PATH"
else
  ok, err = pcall(real_dofile, cfg_path)
end

-- Closed script dispatch symbol: only the pinned universal_paste closure is
-- interned when the config leaves it as a function on the global `o` table.
if ok then
  local o_table = rawget(_G, "o")
  if type(o_table) == "table" then
    local universal_paste = rawget(o_table, "universal_paste")
    if type(universal_paste) == "function" then
      local symbol_id = alloc_callback(universal_paste)
      if symbol_id then
        add_line("symbol\tuniversal_paste\t" .. tostring(symbol_id))
      end
    end
    local workspace_mode = rawget(o_table, "workspace_mode")
    if type(workspace_mode) == "function" then
      workspace_mode_fn = workspace_mode
    end
  end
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

if serve_mode and ok then
  loaded = true
  emit_runtime("serve_ready")
  while true do
    local line = io.read("*l")
    if not line then
      break
    end
    if line:sub(1, 6) == "state " then
      set_state(line:sub(7))
    elseif line:sub(1, 5) == "call " then
      local rest = line:sub(6):match("^%s*(.-)%s*$") or ""
      local token, tail = rest:match("^(%S+)%s*(.*)$")
      if token and token:match("^%d+$") then
        if tail == "" then
          run_callback(tonumber(token))
        else
          emit_runtime("protocol_error")
        end
      elseif token and EVENT_ALLOW[token] then
        local id_raw, payload = tail:match("^(%d+)%s*(.*)$")
        if id_raw then
          run_event(token, tonumber(id_raw), payload)
        else
          emit_runtime("protocol_error")
        end
      else
        emit_runtime("protocol_error")
      end
    elseif line:sub(1, 7) == "invoke " then
      local rest = line:sub(8)
      local seq, op, ws_raw, mode = rest:match("^([1-9]%d*) (workspace_mode) ([1-9]%d?) (%S+)$")
      local fn_seq, fn_hex = rest:match("^([1-9]%d*) dispatch_fn (%x+)$")
      local ev_seq, ev_hex = rest:match("^([1-9]%d*) eval (%x+)$")
      local fn_fn = nil
      local fn_shape = false
      if fn_seq then
        local src = from_hex(fn_hex):match("^%s*(.-)%s*$") or ""
        fn_shape = #src >= 1 and #src <= 512 and src:sub(1, 9) == "function("
          and src:sub(-3) == "end" and not src:sub(-4, -4):match("[%w_]")
        if fn_shape then
          -- Restricted environment: the dispatched function sees only `hl`;
          -- no _G, os, io or string library is reachable.
          local chunk = real_load("return " .. src, "=dispatch", "t", { hl = hl })
          local loaded, value = pcall(chunk)
          if loaded and type(value) == "function" then fn_fn = value end
        end
      end
      if ev_seq then
        local src = from_hex(ev_hex)
        local ev_ok = #src >= 1 and #src <= 2048 and src:match("%S") ~= nil
        if ev_ok then
          for i = 1, #src do
            local b = src:byte(i)
            if (b < 32 and b ~= 9 and b ~= 10) or b > 126 then ev_ok = false break end
          end
        end
        if not ev_ok or tonumber(ev_seq) > 0x7fffffff then
          emit_runtime("protocol_error")
        else
          local chunk = real_load(src, "=eval", "t", _G)
          if not chunk then
            emit_runtime("invoked " .. ev_seq .. " error")
          else
            eval_active, eval_ok, eval_bad = true, false, false
            in_callback = true
            runtime_action_count = 0
            local ran = pcall(chunk)
            in_callback = false
            eval_active = false
            emit_runtime("invoked " .. ev_seq .. (ran and eval_ok and not eval_bad and " ok" or " error"))
          end
        end
      elseif fn_seq then
        if not fn_shape then
          emit_runtime("protocol_error")
        elseif not fn_fn then
          emit_runtime("invoked " .. fn_seq .. " error")
        else
          in_callback = true
          runtime_action_count = 0
          local ran = pcall(fn_fn)
          in_callback = false
          emit_runtime("invoked " .. fn_seq .. (ran and " ok" or " error"))
        end
      elseif not seq or seq:match("^0") or tonumber(seq) > 0x7fffffff
          or (mode ~= "dwindle" and mode ~= "floating" and mode ~= "scrolling")
          or not tonumber(ws_raw) or tonumber(ws_raw) > MAX_WORKSPACE_SLOTS then
        emit_runtime("protocol_error")
      elseif type(workspace_mode_fn) ~= "function" then
        emit_runtime("invoked " .. seq .. " unavailable")
      else
        in_callback = true
        runtime_action_count = 0
        local ran = pcall(workspace_mode_fn, { workspace = ws_raw, mode = mode })
        in_callback = false
        emit_runtime("invoked " .. seq .. (ran and " ok" or " error"))
      end
    elseif line:sub(1, 5) == "fire " then
      local id = tonumber(line:sub(6):match("^%s*(%d+)%s*$"))
      if id then
        run_callback(id)
      else
        emit_runtime("protocol_error")
      end
    elseif line == "quit" then
      break
    elseif line ~= "" then
      emit_runtime("protocol_error")
    end
  end
end
