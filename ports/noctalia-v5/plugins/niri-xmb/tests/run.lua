-- Deterministic harness for bar.luau.
--
-- There is no Luau analyzer in this repository, so the plugin is loaded with
-- LuaJIT and driven through mocked Noctalia globals. Run from anywhere:
--
--   luajit ports/noctalia-v5/plugins/niri-xmb/tests/run.lua
--
-- The harness covers stream framing, batching, fallback polling, input
-- intents, and stale callback handling. It does not replace a live session.

local script = debug.getinfo(1, "S").source
if script:sub(1, 1) == "@" then
    script = script:sub(2)
end
local scriptDir = script:match("^(.*)/[^/]+$") or "."
local barPath = scriptDir .. "/../bar.luau"

-- Minimal JSON ---------------------------------------------------------------

local json = {}

local function jsonQuote(value)
    local text = tostring(value)
    text = text:gsub("\\", "\\\\")
    text = text:gsub('"', '\\"')
    text = text:gsub("\n", "\\n")
    text = text:gsub("\r", "\\r")
    text = text:gsub("\t", "\\t")
    return '"' .. text .. '"'
end

local function isArray(value)
    local count = 0
    local maxKey = 0
    for key in pairs(value) do
        if type(key) ~= "number" or key < 1 or key ~= math.floor(key) then
            return false
        end
        if key > maxKey then
            maxKey = key
        end
        count = count + 1
    end
    if count == 0 then
        return true
    end
    return maxKey == count
end

local function encodeValue(value)
    local kind = type(value)
    if kind == "nil" then
        return "null"
    elseif kind == "boolean" then
        return value and "true" or "false"
    elseif kind == "number" then
        if value ~= value or value == math.huge or value == -math.huge then
            error("cannot encode a non-finite number")
        end
        if value == math.floor(value) then
            return string.format("%d", value)
        end
        return tostring(value)
    elseif kind == "string" then
        return jsonQuote(value)
    elseif kind == "table" then
        local parts = {}
        if isArray(value) then
            for index = 1, #value do
                parts[#parts + 1] = encodeValue(value[index])
            end
            return "[" .. table.concat(parts, ",") .. "]"
        end
        for key, item in pairs(value) do
            parts[#parts + 1] = jsonQuote(key) .. ":" .. encodeValue(item)
        end
        table.sort(parts)
        return "{" .. table.concat(parts, ",") .. "}"
    end
    error("cannot encode " .. kind)
end

json.encode = encodeValue

function json.decode(text)
    local position = 1

    local function skipSpace()
        while position <= #text do
            local char = text:sub(position, position)
            if char ~= " " and char ~= "\n" and char ~= "\r" and char ~= "\t" then
                return
            end
            position = position + 1
        end
    end

    local parseValue

    local function parseString()
        position = position + 1
        local parts = {}
        while true do
            local char = text:sub(position, position)
            if char == "" then
                error("unterminated string")
            elseif char == '"' then
                position = position + 1
                return table.concat(parts)
            elseif char == "\\" then
                local escape = text:sub(position + 1, position + 1)
                position = position + 2
                if escape == '"' or escape == "\\" or escape == "/" then
                    parts[#parts + 1] = escape
                elseif escape == "b" then
                    parts[#parts + 1] = "\b"
                elseif escape == "f" then
                    parts[#parts + 1] = "\f"
                elseif escape == "n" then
                    parts[#parts + 1] = "\n"
                elseif escape == "r" then
                    parts[#parts + 1] = "\r"
                elseif escape == "t" then
                    parts[#parts + 1] = "\t"
                elseif escape == "u" then
                    local hex = text:sub(position, position + 3)
                    position = position + 4
                    local code = tonumber(hex, 16)
                    if code == nil then
                        error("bad unicode escape")
                    end
                    if code < 128 then
                        parts[#parts + 1] = string.char(code)
                    elseif code < 2048 then
                        parts[#parts + 1] = string.char(192 + math.floor(code / 64), 128 + code % 64)
                    else
                        parts[#parts + 1] = string.char(
                            224 + math.floor(code / 4096),
                            128 + math.floor(code / 64) % 64,
                            128 + code % 64
                        )
                    end
                else
                    error("bad escape")
                end
            else
                parts[#parts + 1] = char
                position = position + 1
            end
        end
    end

    local function parseNumber()
        local start = position
        if text:sub(position, position) == "-" then
            position = position + 1
        end
        while text:sub(position, position):match("%d") do
            position = position + 1
        end
        if text:sub(position, position) == "." then
            position = position + 1
            while text:sub(position, position):match("%d") do
                position = position + 1
            end
        end
        local exponent = text:sub(position, position)
        if exponent == "e" or exponent == "E" then
            position = position + 1
            local sign = text:sub(position, position)
            if sign == "+" or sign == "-" then
                position = position + 1
            end
            while text:sub(position, position):match("%d") do
                position = position + 1
            end
        end
        local number = tonumber(text:sub(start, position - 1))
        if number == nil then
            error("bad number")
        end
        return number
    end

    local function parseArray()
        position = position + 1
        local result = {}
        skipSpace()
        if text:sub(position, position) == "]" then
            position = position + 1
            return result
        end
        while true do
            result[#result + 1] = parseValue()
            skipSpace()
            local char = text:sub(position, position)
            if char == "]" then
                position = position + 1
                return result
            elseif char == "," then
                position = position + 1
                skipSpace()
            else
                error("expected , or ]")
            end
        end
    end

    local function parseObject()
        position = position + 1
        local result = {}
        skipSpace()
        if text:sub(position, position) == "}" then
            position = position + 1
            return result
        end
        while true do
            if text:sub(position, position) ~= '"' then
                error("expected object key")
            end
            local key = parseString()
            skipSpace()
            if text:sub(position, position) ~= ":" then
                error("expected :")
            end
            position = position + 1
            skipSpace()
            result[key] = parseValue()
            skipSpace()
            local char = text:sub(position, position)
            if char == "}" then
                position = position + 1
                return result
            elseif char == "," then
                position = position + 1
                skipSpace()
            else
                error("expected , or }")
            end
        end
    end

    parseValue = function()
        skipSpace()
        local char = text:sub(position, position)
        if char == "{" then
            return parseObject()
        elseif char == "[" then
            return parseArray()
        elseif char == '"' then
            return parseString()
        elseif char == "t" and text:sub(position, position + 3) == "true" then
            position = position + 4
            return true
        elseif char == "f" and text:sub(position, position + 4) == "false" then
            position = position + 5
            return false
        elseif char == "n" and text:sub(position, position + 3) == "null" then
            position = position + 4
            return nil
        else
            return parseNumber()
        end
    end

    local value = parseValue()
    skipSpace()
    if position <= #text then
        error("trailing data: " .. text:sub(position))
    end
    return value
end

-- Fixtures -------------------------------------------------------------------

local function window(id, title, focused, floating)
    return {
        id = id,
        title = title or ("window " .. tostring(id)),
        app_id = "app" .. tostring(id),
        focused = focused or false,
        urgent = false,
        floating = floating or false,
    }
end

local function snapshot(generation, revision, options)
    options = options or {}
    local activeWorkspace = options.activeWorkspace or 1
    local focusedWindow = options.focusedWindow
    local windowsByWorkspace = options.windowsByWorkspace or {
        [1] = {
            window(10, options.title or "alpha", focusedWindow == 10),
            window(11, "beta", focusedWindow == 11),
        },
        [2] = {
            window(20, "gamma", focusedWindow == 20),
        },
        [3] = {
            window(30, "delta", focusedWindow == 30),
        },
    }
    local workspaceIds = options.workspaceIds or { 1, 2, 3 }
    local workspaces = {}
    for _, workspaceId in ipairs(workspaceIds) do
        workspaces[#workspaces + 1] = {
            id = workspaceId,
            name = tostring(workspaceId),
            active = workspaceId == activeWorkspace,
            active_window = (function()
                local windows = windowsByWorkspace[workspaceId] or {}
                return windows[1] and windows[1].id or nil
            end)(),
            windows = windowsByWorkspace[workspaceId] or {},
        }
    end
    return {
        generation = generation,
        content_revision = revision or 0,
        focused_window = focusedWindow,
        outputs = {
            {
                name = "eDP-1",
                x = 100,
                y = 200,
                width = 1920,
                height = 1080,
                workspaces = workspaces,
            },
        },
    }
end

-- Mock environment -----------------------------------------------------------

local defaults = {
    backend_command = "niri-xmb",
    target_output = "eDP-1",
    poll_interval_ms = 250,
    icon_size = 22,
    allow_drag = true,
    allow_column_join = false,
    preserve_cursor_after_drag = true,
    hide_empty_workspaces = false,
    hide_when_output_missing = false,
    active_indicator_mode = "dot",
    group_opacity = 0.95,
}

local function copyTable(source)
    local result = {}
    for key, value in pairs(source) do
        result[key] = value
    end
    return result
end

local function node(props, children)
    local result = {}
    for key, value in pairs(props or {}) do
        result[key] = value
    end
    result.children = children or {}
    return result
end

local function newEnvironment()
    local env = {
        now = 1000,
        settings = copyTable(defaults),
        renders = 0,
        lastTree = nil,
        logs = {},
        async = {},
        reads = {},
        pendingReads = {},
        pendingStatus = {},
        pendingSnapshots = {},
        intervals = {},
        streamStarts = 0,
        streamStartOk = true,
        streamCallback = nil,
        streamCommand = nil,
        hasRunStream = true,
        deferReads = false,
        deferStatus = false,
        deferSnapshots = false,
        mirrorContents = nil,
        mirrorError = nil,
        statusStdout = '{"snapshot_mirror":"/run/niri-xmb.snapshot.json"}\n',
        snapshotStdout = nil,
        instance = "instance-a",
        iconPath = nil,
    }

    local noctalia = {
        nowMs = function()
            return env.now
        end,
        log = function(message)
            env.logs[#env.logs + 1] = tostring(message)
        end,
        getConfig = function(key)
            return env.settings[key]
        end,
        setUpdateInterval = function(interval)
            env.intervals[#env.intervals + 1] = interval
        end,
        runAsync = function(commandText, callback)
            local record = { command = commandText, callback = callback, called = false }
            env.async[#env.async + 1] = record
            if callback ~= nil then
                if commandText:find("'status'", 1, true) then
                    if env.deferStatus then
                        env.pendingStatus[#env.pendingStatus + 1] = record
                    else
                        record.called = true
                        callback({ exitCode = 0, stdout = env.statusStdout, stderr = "" })
                    end
                elseif commandText:find("'snapshot'", 1, true) then
                    if env.deferSnapshots then
                        env.pendingSnapshots[#env.pendingSnapshots + 1] = record
                    else
                        record.called = true
                        callback({ exitCode = 0, stdout = env.snapshotStdout or "", stderr = "" })
                    end
                end
            end
            return true
        end,
        readFileAsync = function(path, callback)
            local record = { path = path, callback = callback, completed = false }
            env.reads[#env.reads + 1] = record
            if env.deferReads then
                env.pendingReads[#env.pendingReads + 1] = record
            else
                record.completed = true
                callback(env.mirrorContents, env.mirrorError)
            end
            return true
        end,
        appIconPath = function()
            return env.iconPath
        end,
        json = {
            decode = json.decode,
            encode = json.encode,
        },
    }

    if env.hasRunStream then
        noctalia.runStream = function(commandText, callback)
            env.streamStarts = env.streamStarts + 1
            env.streamCommand = commandText
            env.streamCallback = callback
            return env.streamStartOk
        end
    end

    env.noctalia = noctalia
    env.barWidget = {
        outputName = function()
            return "eDP-1"
        end,
        render = function(tree)
            env.renders = env.renders + 1
            env.lastTree = tree
        end,
    }
    env.ui = {
        row = node,
        column = node,
        box = node,
        glyph = node,
        image = node,
        dragSource = node,
        dropZone = node,
    }
    return env
end

local function loadPlugin(env)
    _G.noctalia = env.noctalia
    _G.barWidget = env.barWidget
    _G.ui = env.ui
    _G.update = nil
    _G.onScroll = nil
    _G.onConfigChanged = nil
    local chunk, compileError = loadfile(barPath)
    if chunk == nil then
        error("bar.luau does not compile: " .. tostring(compileError))
    end
    chunk()
    return env
end

-- Tree helpers ---------------------------------------------------------------

local function findNode(tree, key)
    if type(tree) ~= "table" then
        return nil
    end
    if tree.key == key then
        return tree
    end
    for _, child in ipairs(tree.children or {}) do
        local found = findNode(child, key)
        if found ~= nil then
            return found
        end
    end
    return nil
end

local function containsKey(tree, key)
    return findNode(tree, key) ~= nil
end

local function commands(env)
    local result = {}
    for _, record in ipairs(env.async) do
        result[#result + 1] = record.command
    end
    return result
end

local function findCommand(env, needle)
    for index, record in ipairs(env.async) do
        if record.command:find(needle, 1, true) then
            return record, index
        end
    end
    return nil
end

local function lastCommand(env, needle)
    local found = nil
    for _, record in ipairs(env.async) do
        if record.command:find(needle, 1, true) then
            found = record
        end
    end
    return found
end

local function countCommands(env, needle)
    local count = 0
    for _, record in ipairs(env.async) do
        if record.command:find(needle, 1, true) then
            count = count + 1
        end
    end
    return count
end

local function hasLog(env, needle)
    for _, message in ipairs(env.logs) do
        if message:find(needle, 1, true) then
            return true
        end
    end
    return false
end

local function lastInterval(env)
    return env.intervals[#env.intervals]
end

local function emit(env, frame)
    assert(env.streamCallback ~= nil, "no stream callback registered")
    env.streamCallback(json.encode(frame))
end

local function emitHello(env, instance)
    emit(env, { type = "hello", protocol = 1, schema = 1, instance = instance or env.instance })
end

local function emitSnapshot(env, value, instance, epoch)
    local frame = {
        type = "snapshot",
        protocol = 1,
        schema = 1,
        instance = instance or env.instance,
        generation = value.generation,
        snapshot = value,
    }
    if epoch ~= nil then
        frame.epoch = epoch
    end
    emit(env, frame)
end

local function emitConnectionLost(env)
    emit(env, {
        type = "connection",
        protocol = 1,
        connected = false,
        reason = "daemon socket closed",
    })
end

local function setMirror(env, value)
    env.mirrorContents = json.encode(value)
end

local function scrollEnvironment()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    update()
    return env
end

local function advance(env, milliseconds)
    env.now = env.now + milliseconds
    update()
end

-- Test runner ----------------------------------------------------------------

local tests = {}
local failures = 0

local function test(name, fn)
    tests[#tests + 1] = { name = name, run = fn }
end

local function assertEqual(actual, expected, message)
    if actual ~= expected then
        error(string.format("%s (expected %s, got %s)", message or "values differ", tostring(expected), tostring(actual)), 2)
    end
end

local function assertTrue(value, message)
    if not value then
        error(message or "expected truthy value", 2)
    end
end

local function assertFalse(value, message)
    if value then
        error(message or "expected falsy value", 2)
    end
end

local function assertRenderDelta(env, before, expected, message)
    assertEqual(env.renders - before, expected, message or "unexpected render count")
end

local function assertCycleDelta(env, needle, delta, message)
    local command = lastCommand(env, needle)
    assertTrue(command ~= nil, message or "scroll command missing")
    assertTrue(
        command.command:find("'" .. tostring(delta) .. "'", 1, true) ~= nil,
        (message or "scroll command") .. " (expected delta " .. tostring(delta) .. ")"
    )
end

-- Tests ----------------------------------------------------------------------

test("stream snapshot applies on the next tick and stops polling", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    assertTrue(containsKey(env.lastTree, "workspace-auto-1"), "baseline workspace is rendered")

    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20 }))
    local before = env.renders
    update()
    assertRenderDelta(env, before, 1, "one render for the stream frame")
    assertTrue(containsKey(env.lastTree, "workspace-auto-2"), "new workspace is rendered")
    assertEqual(lastInterval(env), 16, "streaming uses a fast tick")

    local reads = #env.reads
    local processes = #env.async
    for _ = 1, 60 do
        env.now = env.now + 16
        update()
    end
    assertEqual(#env.reads, reads, "healthy streaming does not read the mirror")
    assertEqual(#env.async, processes, "healthy streaming does not spawn a process")
end)

test("event bursts coalesce to the newest frame and one render", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20 }))
    update()

    local before = env.renders
    emitSnapshot(env, snapshot(3, 0, { activeWorkspace = 2, focusedWindow = 20, title = "older frame" }))
    emitSnapshot(env, snapshot(4, 0, { activeWorkspace = 2, focusedWindow = 20, title = "newest frame" }))
    update()
    assertRenderDelta(env, before, 1, "two frames render once")
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "newest frame", "newest frame wins")
end)

test("title-only revision is delivered but duplicate frames are not", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(5, 1, { activeWorkspace = 1, focusedWindow = 10, title = "first" }))
    update()
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "first")

    local before = env.renders
    emitSnapshot(env, snapshot(5, 2, { activeWorkspace = 1, focusedWindow = 10, title = "second" }))
    update()
    assertRenderDelta(env, before, 1, "a title-only revision renders")
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "second")

    before = env.renders
    emitSnapshot(env, snapshot(5, 2, { activeWorkspace = 1, focusedWindow = 10, title = "second" }))
    update()
    assertRenderDelta(env, before, 0, "a duplicate frame does not render")
end)

test("older generations cannot replace a newer one", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(8, 0, { activeWorkspace = 2, focusedWindow = 20 }))
    update()

    local before = env.renders
    emitSnapshot(env, snapshot(7, 9, { activeWorkspace = 3, focusedWindow = 30 }))
    update()
    assertRenderDelta(env, before, 0, "older generation is ignored")
    assertTrue(containsKey(env.lastTree, "workspace-auto-2"), "newer state survived")
end)

test("polling fallback works when the stream API is absent", function()
    local env = newEnvironment()
    env.noctalia.runStream = nil
    setMirror(env, snapshot(1, 0, { activeWorkspace = 2, focusedWindow = 20 }))
    loadPlugin(env)
    update()
    assertTrue(containsKey(env.lastTree, "workspace-auto-2"), "mirror state is applied")
    assertEqual(lastInterval(env), 250, "fallback uses the configured interval")
    local reads = #env.reads

    env.now = env.now + 250
    update()
    assertTrue(#env.reads > reads, "fallback keeps reading the mirror")
end)

test("connection loss switches to fallback and recovery switches back", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20 }))
    update()
    assertEqual(lastInterval(env), 16)

    emitConnectionLost(env)
    update()
    assertEqual(lastInterval(env), 250, "fallback interval after disconnect")
    local reads = #env.reads
    env.now = env.now + 250
    update()
    assertTrue(#env.reads > reads, "fallback resumed a mirror read")

    setMirror(env, snapshot(3, 0, { activeWorkspace = 3, focusedWindow = 30 }))
    emitHello(env)
    emitSnapshot(env, snapshot(3, 0, { activeWorkspace = 3, focusedWindow = 30 }))
    update()
    assertEqual(lastInterval(env), 16, "stream recovery restores the fast tick")
    assertTrue(containsKey(env.lastTree, "workspace-auto-3"), "recovered snapshot is rendered")
end)

test("stream launches retry with bounded backoff and stop at the cap", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    assertEqual(env.streamStarts, 1, "initial launch")

    env.now = env.now + 1600
    update()
    assertEqual(env.streamStarts, 1, "no retry before backoff")

    env.now = env.now + 2100
    update()
    assertEqual(env.streamStarts, 2, "first retry after the start deadline")

    env.now = env.now + 1600
    update()
    env.now = env.now + 4100
    update()
    assertEqual(env.streamStarts, 3, "second retry")

    env.now = env.now + 1600
    update()
    env.now = env.now + 8100
    update()
    env.now = env.now + 30000
    update()
    assertEqual(env.streamStarts, 3, "launch cap is enforced")
    assertTrue(hasLog(env, "launch limit reached"), "the cap is reported once")
end)

test("the stream end sentinel triggers one bounded relaunch", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20 }))
    update()

    emit(env, { type = "stream_end" })
    update()
    assertEqual(lastInterval(env), 250, "fallback while the stream is gone")
    local before = env.streamStarts
    env.now = env.now + 2100
    update()
    assertEqual(env.streamStarts, before + 1, "relaunch after backoff")
end)

test("a new daemon instance resets generation ordering", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env, "instance-a")
    emitSnapshot(env, snapshot(10, 0, { activeWorkspace = 2, focusedWindow = 20 }), "instance-a")
    update()
    assertTrue(containsKey(env.lastTree, "workspace-auto-2"))

    emitHello(env, "instance-b")
    emitSnapshot(env, snapshot(1, 0, { activeWorkspace = 3, focusedWindow = 30 }), "instance-b")
    update()
    assertTrue(containsKey(env.lastTree, "workspace-auto-3"), "lower generation from a new instance applies")

    local before = env.renders
    emitSnapshot(env, snapshot(11, 0, { activeWorkspace = 1, focusedWindow = 10 }), "instance-a")
    update()
    assertRenderDelta(env, before, 0, "a stale instance frame is ignored")
    assertTrue(containsKey(env.lastTree, "workspace-auto-3"))
end)

test("a stale poll result cannot roll back a newer stream frame", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20 }))
    update()

    env.deferReads = true
    env.now = env.now + 30000
    update()
    assertTrue(#env.pendingReads > 0, "the resync read is outstanding")

    emitSnapshot(env, snapshot(3, 0, { activeWorkspace = 3, focusedWindow = 30 }))
    update()
    assertTrue(containsKey(env.lastTree, "workspace-auto-3"))

    env.deferReads = false
    local pending = table.remove(env.pendingReads, 1)
    pending.completed = true
    pending.callback(json.encode(snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20 })), nil)
    update()
    assertTrue(containsKey(env.lastTree, "workspace-auto-3"), "the older poll result was discarded")
end)

test("focus dispatch is immediate and confirms from the next snapshot", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()

    local node11 = findNode(env.lastTree, "window-11")
    assertTrue(node11 ~= nil and node11.onClick ~= nil, "window 11 is clickable")
    node11.onClick()
    local command = findCommand(env, "focus-window")
    assertTrue(command ~= nil, "focus command dispatched immediately")
    assertTrue(command.command:find("'11'", 1, true) ~= nil, "focus target is window 11")

    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 1, focusedWindow = 11 }))
    update()
    env.now = env.now + 5000
    update()
    assertFalse(hasLog(env, "focus was not confirmed"), "confirmed focus does not time out")
end)

test("a contradictory focus snapshot clears the intent", function()
    local env = newEnvironment()
    local base = snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    findNode(env.lastTree, "window-11").onClick()
    local windows = {
        window(10, "alpha", false),
        window(11, "beta", false),
        window(12, "external", true),
    }
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 1, focusedWindow = 12, windowsByWorkspace = { [1] = windows } }))
    update()
    env.now = env.now + 5000
    update()
    assertFalse(hasLog(env, "focus was not confirmed"), "contradiction clears the expectation")
end)

test("an unconfirmed focus intent times out and refreshes", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    update()

    findNode(env.lastTree, "window-11").onClick()
    local reads = #env.reads
    env.now = env.now + 2500
    update()
    assertTrue(hasLog(env, "focus was not confirmed"), "timeout is reported")
    assertTrue(#env.reads > reads, "timeout forces a refresh")
end)

test("wheel bursts coalesce, keep the real step count, and confirm", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    update()

    onScroll("vertical", 5, true)
    env.now = env.now + 41
    update()
    local command = findCommand(env, "cycle-workspace")
    assertTrue(command ~= nil, "wheel action dispatched")
    assertTrue(command.command:find("'5'", 1, true) ~= nil, "all five steps are kept")

    emitSnapshot(env, snapshot(3, 0, { activeWorkspace = 2, focusedWindow = 10 }))
    update()
    env.now = env.now + 5000
    update()
    assertFalse(hasLog(env, "workspace cycle was not confirmed"), "an expected target clears the intent")
end)

-- Verifies plugin command dispatch and intent reconciliation for queued wheel
-- bursts. Daemon consecutive-cycle targeting is verified in Rust DaemonCore.
test("queued wheel targets accumulate until a snapshot arrives", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 10 }))
    update()

    onScroll("vertical", 1, true)
    env.now = env.now + 41
    update()
    onScroll("vertical", 1, true)
    env.now = env.now + 41
    update()
    assertEqual(countCommands(env, "cycle-workspace"), 2, "each coalesced burst dispatches")

    emitSnapshot(env, snapshot(3, 0, { activeWorkspace = 3, focusedWindow = 10 }))
    update()
    env.now = env.now + 5000
    update()
    assertFalse(hasLog(env, "workspace cycle was not confirmed"), "the accumulated target confirms")
end)

test("an unconfirmed wheel intent times out and refreshes", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    update()

    onScroll("vertical", -1, true)
    env.now = env.now + 41
    update()
    local reads = #env.reads
    env.now = env.now + 2500
    update()
    assertTrue(hasLog(env, "workspace cycle was not confirmed"), "timeout is reported")
    assertTrue(#env.reads > reads, "timeout forces a refresh")
end)

test("touchpad fractions accumulate to one complete step", function()
    local env = scrollEnvironment()
    onScroll("vertical", 0.4, true)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 0, "a sub-step must not scroll")
    onScroll("vertical", 0.4, false)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 0, "two sub-steps are still below one step")
    onScroll("vertical", 0.2, false)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 1, "the accumulated step dispatches once")
    assertCycleDelta(env, "cycle-workspace", 1)
end)

test("a large fractional frame adds at most one step", function()
    local env = scrollEnvironment()
    onScroll("vertical", 0.9, true)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 0)
    onScroll("vertical", 0.9, false)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 1)
    assertCycleDelta(env, "cycle-workspace", 1)
    onScroll("vertical", 0.9, false)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 1, "overshoot is discarded, not queued")
end)

test("fractional scroll is independent per axis", function()
    local env = scrollEnvironment()
    onScroll("vertical", 0.6, true)
    onScroll("horizontal", 0.6, true)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 0)
    assertEqual(countCommands(env, "cycle-window"), 0)
    onScroll("vertical", 0.4, false)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 1)
    assertEqual(countCommands(env, "cycle-window"), 0)
    onScroll("horizontal", 0.4, false)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 1)
    assertEqual(countCommands(env, "cycle-window"), 1)
    assertCycleDelta(env, "cycle-window", 1)
end)

test("fractional direction reversal clears the residue", function()
    local env = scrollEnvironment()
    onScroll("vertical", 0.6, true)
    onScroll("vertical", -0.6, false)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 0)
    onScroll("vertical", -0.4, false)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 1)
    assertCycleDelta(env, "cycle-workspace", -1)
end)

test("integer bursts keep their count and their fraction", function()
    local env = scrollEnvironment()
    onScroll("vertical", 2.5, true)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 1)
    assertCycleDelta(env, "cycle-workspace", 2)
    onScroll("vertical", 0.5, false)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 2)
    assertCycleDelta(env, "cycle-workspace", 1)
end)

test("a new gesture or zero start clears the fractional residue", function()
    local env = scrollEnvironment()
    onScroll("vertical", 0.6, false)
    onScroll("vertical", 0.6, true)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 0, "a new gesture must not complete the old residue")
    onScroll("vertical", 0.6, false)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 1)
    onScroll("vertical", 0.6, false)
    onScroll("vertical", 0, true)
    onScroll("vertical", 0.6, false)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 1, "a zero start must not complete the old residue")
end)

test("config change clears the fractional scroll residue", function()
    local env = scrollEnvironment()
    onScroll("vertical", 0.6, false)
    onConfigChanged()
    onScroll("vertical", 0.6, false)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 0, "config change starts a fresh residue")
end)

test("drop preview survives a stale reply and the newest reply reconciles", function()
    local env = newEnvironment()
    local base = snapshot(1, 0, {
        activeWorkspace = 1,
        focusedWindow = 10,
        workspaceIds = { 1, 2 },
        windowsByWorkspace = {
            [1] = { window(10, "alpha", true) },
            [2] = { window(20, "beta", false) },
        },
    })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    local targetTwo = findNode(env.lastTree, "workspace-auto-2")
    assertTrue(targetTwo ~= nil and targetTwo.onDrop ~= nil, "workspace 2 accepts a drop")
    targetTwo.onDrop("10", "2|0|0.5", 10, 10)
    local first = findCommand(env, "'drop'")
    assertTrue(first ~= nil, "first drop dispatched")
    assertTrue(containsKey(env.lastTree, "window-10"), "optimistic preview exists")

    local targetOne = findNode(env.lastTree, "workspace-auto-1") or findNode(env.lastTree, "workspace-empty-1")
    assertTrue(targetOne ~= nil and targetOne.onDrop ~= nil, "workspace 1 accepts a drop")
    targetOne.onDrop("20", "1|0|0.5", 10, 10)
    local drops = 0
    local second
    for _, record in ipairs(env.async) do
        if record.command:find("'drop'", 1, true) then
            drops = drops + 1
            second = record
        end
    end
    assertEqual(drops, 2, "second drop dispatched")
    local rendersBeforeStale = env.renders

    first.callback({ exitCode = 1, stderr = "error: stale failure" })
    assertRenderDelta(env, rendersBeforeStale, 0, "a stale reply does not repaint")
    assertFalse(hasLog(env, "drop failed"), "a stale reply is not logged as the current drop")

    local reads = #env.reads
    second.callback({ exitCode = 0, stdout = "ok\n" })
    assertTrue(#env.reads > reads, "the newest reply pulls canonical state")
end)

test("a drop preview expires without a reply", function()
    local env = newEnvironment()
    local base = snapshot(1, 0, {
        activeWorkspace = 1,
        focusedWindow = 10,
        workspaceIds = { 1, 2 },
        windowsByWorkspace = {
            [1] = { window(10, "alpha", true) },
            [2] = { window(20, "beta", false) },
        },
    })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    local targetTwo = findNode(env.lastTree, "workspace-auto-2")
    assertTrue(targetTwo ~= nil and targetTwo.onDrop ~= nil, "workspace 2 accepts a drop")
    targetTwo.onDrop("10", "2|0|0.5", 10, 10)
    local before = env.renders
    env.now = env.now + 3001
    update()
    assertTrue(hasLog(env, "drop preview expired"), "expiry is reported")
    assertTrue(env.renders > before, "expiry repaints canonical state")
end)

test("insertion markers expand on drag and sources keep their slot", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    update()

    -- Every window has a before marker, and the last window an after marker.
    -- A targeted marker expands to the dragged icon's width (host-side
    -- expandOnDrag), so the strip opens a gap at the insertion point.
    local before = findNode(env.lastTree, "before-11")
    assertTrue(before ~= nil, "before marker rendered")
    assertEqual(before.expandOnDrag, true, "before marker expands on drag")
    assertEqual(before.width, 4, "before marker stays thin at rest")
    assertEqual(before.height, 28, "before marker spans the item height")
    assertEqual(before.value, "1|11|0.25", "before marker targets the left edge")
    local after = findNode(env.lastTree, "after-11")
    assertTrue(after ~= nil, "after marker rendered")
    assertEqual(after.expandOnDrag, true, "after marker expands on drag")
    assertEqual(after.value, "1|11|0.75", "after marker targets the right edge")

    -- The dragged icon keeps its slot, so the strip does not jump at drag
    -- start; only the expanded marker animates a gap open.
    local source = findNode(env.lastTree, "window-10")
    assertTrue(source ~= nil, "window rendered")
    assertEqual(source.liftFromLayout, false, "drag source keeps its layout slot")
    assertEqual(source.dragType, "niri-window", "drag source type")

    -- Dropping straight onto a workspace pill appends to that workspace.
    local workspaceTwo = findNode(env.lastTree, "workspace-auto-2")
    assertTrue(workspaceTwo ~= nil and workspaceTwo.onDrop ~= nil, "workspace accepts a drop")
    assertEqual(workspaceTwo.value, "2|0|0.5", "workspace drop appends")

    -- Dropping on an in-between marker inserts before its target window.
    before.onDrop("20", before.value, 10, 10)
    local drop = findCommand(env, "'drop'")
    assertTrue(drop ~= nil, "marker drop dispatched")
    assertTrue(drop.command:find("'--target-window-id' '11'", 1, true) ~= nil, "marker drop targets window 11")
    local workspaceOne = findNode(env.lastTree, "workspace-auto-1")
    local row = findNode(workspaceOne, "windows")
    local order = {}
    for index, child in ipairs(row.children) do
        order[child.key] = index
    end
    assertTrue(order["window-20"] ~= nil, "dropped window previews in workspace 1")
    assertTrue(order["window-20"] < order["window-11"], "dropped window previews before window 11")
end)

test("releasing a drag over its own slot cancels without an error", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    update()

    local own = findNode(env.lastTree, "before-11")
    assertTrue(own ~= nil, "marker beside window 11 rendered")
    local renders = env.renders
    own.onDrop("11", own.value, 10, 10)
    assertTrue(findCommand(env, "'drop'") == nil, "a self drop does not reach the daemon")
    assertRenderDelta(env, renders, 0, "a self drop leaves the strip untouched")
    assertFalse(hasLog(env, "drop failed"), "a self drop is not a failure")
end)

test("malformed stream output falls back instead of crashing", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20 }))
    update()

    env.streamCallback("not json")
    update()
    assertTrue(hasLog(env, "non-JSON"), "protocol failure is reported")
    assertEqual(lastInterval(env), 250, "fallback interval restored")
end)

test("a higher stream epoch accepts a lower generation from the same instance", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env, "instance-a")
    emitSnapshot(env, snapshot(50, 0, { activeWorkspace = 2, focusedWindow = 20, title = "before reconnect" }), "instance-a", 0)
    update()
    assertTrue(containsKey(env.lastTree, "workspace-auto-2"), "initial epoch 0 frame rendered")

    local before = env.renders
    emitSnapshot(env, snapshot(1, 0, { activeWorkspace = 3, focusedWindow = 30, title = "after reconnect" }), "instance-a", 1)
    update()
    assertRenderDelta(env, before, 1, "higher epoch accepts lower generation")
    assertTrue(containsKey(env.lastTree, "workspace-auto-3"), "reconnected workspace rendered")

    before = env.renders
    emitSnapshot(env, snapshot(51, 0, { activeWorkspace = 1, focusedWindow = 10 }), "instance-a", 0)
    update()
    assertRenderDelta(env, before, 0, "older epoch frame is ignored even with higher generation")
    assertTrue(containsKey(env.lastTree, "workspace-auto-3"), "epoch 1 state survived")
end)

test("expired poll callbacks do not clear a newer poll or mirror path", function()
    local env = newEnvironment()
    env.noctalia.runStream = nil
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    assertTrue(containsKey(env.lastTree, "workspace-auto-1"), "baseline mirror loaded")
    assertEqual(countCommands(env, "'status'"), 1, "mirror path learned once")

    -- Start deferred poll 1, expire it, and let poll 2 start.
    env.deferReads = true
    advance(env, 250)
    assertEqual(#env.pendingReads, 1, "poll 1 is in flight")
    local poll1 = env.pendingReads[1]

    advance(env, 1000)
    assertEqual(#env.pendingReads, 2, "poll 2 starts after poll 1 deadline")
    local poll2 = env.pendingReads[2]
    local readsAfterPoll2 = #env.reads
    local snapshotsBefore = countCommands(env, "'snapshot'")

    -- Late poll 1 error must not clear mirrorPath, spawn fallback snapshot, or unlock poll 3.
    poll1.callback(nil, "late read error")
    assertEqual(countCommands(env, "'snapshot'"), snapshotsBefore, "late error does not spawn fallback process")
    advance(env, 250)
    assertEqual(#env.reads, readsAfterPoll2, "poll 2 stays active so poll 3 does not launch")

    -- Complete poll 2; the next tick must still read mirrorPath without re-learning status.
    poll2.callback(json.encode(snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20 })), nil)
    update()
    assertTrue(containsKey(env.lastTree, "workspace-auto-2"), "poll 2 state applied")

    advance(env, 250)
    assertEqual(#env.reads, readsAfterPoll2 + 1, "mirrorPath remained set for poll 3")
    assertEqual(env.reads[#env.reads].path, "/run/niri-xmb.snapshot.json")
    assertEqual(countCommands(env, "'status'"), 1, "mirrorPath was not cleared")
    local poll3 = env.pendingReads[3]

    -- Expire poll 3 so poll 4 starts, then fire late poll 3 success.
    advance(env, 1000)
    assertEqual(#env.pendingReads, 4, "poll 4 starts after poll 3 deadline")
    local poll4 = env.pendingReads[4]
    local readsAfterPoll4 = #env.reads

    local rendersBeforeStale = env.renders
    poll3.callback(json.encode(snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 })), nil)
    update()
    assertRenderDelta(env, rendersBeforeStale, 0, "late poll 3 success is discarded")
    advance(env, 250)
    assertEqual(#env.reads, readsAfterPoll4, "poll 4 stays active so poll 5 does not launch")

    poll4.callback(json.encode(snapshot(3, 0, { activeWorkspace = 3, focusedWindow = 30 })), nil)
    update()
    assertTrue(containsKey(env.lastTree, "workspace-auto-3"), "poll 4 state applied")
end)

test("non-zero CLI exit logs the error reply text", function()
    local env = newEnvironment()
    local base = snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    findNode(env.lastTree, "window-11").onClick()
    local focusCmd = lastCommand(env, "focus-window")
    assertTrue(focusCmd ~= nil and focusCmd.callback ~= nil, "focus command dispatched")
    local readsBefore = #env.reads
    focusCmd.callback({ exitCode = 1, stdout = "error: window 11 not found\n", stderr = "" })
    assertTrue(hasLog(env, "error: window 11 not found"), "focus failure logs stdout reply")
    assertTrue(#env.reads > readsBefore, "focus failure triggers a refresh")

    local workspaceTwo = findNode(env.lastTree, "workspace-auto-2")
    workspaceTwo.onDrop("10", "2|0|0.5", 10, 10)
    local dropCmd = lastCommand(env, "'drop'")
    assertTrue(dropCmd ~= nil and dropCmd.callback ~= nil, "drop command dispatched")
    dropCmd.callback({ exitCode = 1, stdout = "error: floating target rejected\n", stderr = "" })
    assertTrue(hasLog(env, "error: floating target rejected"), "drop failure logs stdout reply")
    assertTrue(containsKey(env.lastTree, "drop-error"), "drop failure renders error indicator")
end)

test("floating windows omit insertion markers and all-floating workspaces keep a workspace drop zone", function()
    local env = newEnvironment()
    local base = snapshot(1, 0, {
        activeWorkspace = 1,
        focusedWindow = 10,
        workspaceIds = { 1, 2 },
        windowsByWorkspace = {
            [1] = {
                window(10, "tiled-a", true, false),
                window(11, "float-a", false, true),
                window(12, "tiled-b", false, false),
                window(13, "float-b", false, true),
            },
            [2] = {
                window(20, "float-only", false, true),
            },
        },
    })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    assertTrue(containsKey(env.lastTree, "before-10"), "first tiled window gets before marker")
    assertTrue(containsKey(env.lastTree, "before-12"), "second tiled window gets before marker")
    assertTrue(containsKey(env.lastTree, "after-12"), "last tiled window gets after marker")
    assertFalse(containsKey(env.lastTree, "before-11"), "floating window omits before marker")
    assertFalse(containsKey(env.lastTree, "after-11"), "floating window omits after marker")
    assertFalse(containsKey(env.lastTree, "before-13"), "trailing floating window omits before marker")
    assertFalse(containsKey(env.lastTree, "after-13"), "trailing floating window omits after marker")
    assertFalse(containsKey(env.lastTree, "before-20"), "all-floating workspace omits window before marker")
    assertFalse(containsKey(env.lastTree, "after-20"), "all-floating workspace omits window after marker")

    local wsDrop = findNode(env.lastTree, "workspace-drop-2")
    assertTrue(wsDrop ~= nil and wsDrop.onDrop ~= nil, "all-floating workspace includes workspace drop zone")
    assertEqual(wsDrop.value, "2|0|0.5", "all-floating drop zone targets workspace canvas")

    -- Rejecting a floating target window before CLI dispatch.
    local rendersBefore = env.renders
    wsDrop.onDrop("10", "1|11|0.25", 10, 10)
    assertEqual(countCommands(env, "'drop'"), 0, "floating target does not spawn CLI drop")
    assertRenderDelta(env, rendersBefore, 0, "floating target does not render optimistic move")

    -- Dropping onto the all-floating workspace zone dispatches a workspace-level drop.
    wsDrop.onDrop("10", wsDrop.value, 10, 10)
    assertEqual(countCommands(env, "'drop'"), 1, "workspace drop zone dispatches CLI drop")
    local dropCmd = lastCommand(env, "'drop'")
    assertTrue(dropCmd.command:find("'--target-workspace-id' '2'", 1, true) ~= nil, "targets workspace 2")
    assertTrue(dropCmd.command:find("--target-window-id", 1, true) == nil, "omits target window id")
end)

test("dragging a floating source skips optimistic mutation and still dispatches CLI drop", function()
    local env = newEnvironment()
    local base = snapshot(1, 0, {
        activeWorkspace = 1,
        focusedWindow = 10,
        workspaceIds = { 1, 2 },
        windowsByWorkspace = {
            [1] = { window(10, "float-src", true, true) },
            [2] = { window(20, "tiled-dst", false, false) },
        },
    })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    local targetBefore = findNode(env.lastTree, "before-20")
    assertTrue(targetBefore ~= nil, "tiled target marker rendered")
    local rendersBefore = env.renders
    targetBefore.onDrop("10", targetBefore.value, 10, 10)

    assertRenderDelta(env, rendersBefore, 0, "floating source skips optimistic render")
    local ws1 = findNode(env.lastTree, "workspace-auto-1")
    assertTrue(findNode(ws1, "window-10") ~= nil, "floating source remains in workspace 1 until daemon confirms")

    local dropCmd = lastCommand(env, "'drop'")
    assertTrue(dropCmd ~= nil, "floating source still dispatches CLI drop")
    assertTrue(dropCmd.command:find("'--source-window-id' '10'", 1, true) ~= nil)
    assertTrue(dropCmd.command:find("'--target-window-id' '20'", 1, true) ~= nil)

    local readsBefore = #env.reads
    dropCmd.callback({ exitCode = 0, stdout = "ok\n", stderr = "" })
    assertTrue(#env.reads > readsBefore, "daemon reply triggers canonical refresh")
end)

test("continuous scroll flushes bounded batches instead of waiting for a pause", function()
    local env = scrollEnvironment()
    for _ = 1, 10 do
        onScroll("vertical", 1, false)
        advance(env, 16)
    end
    local dispatchedDuringGesture = countCommands(env, "cycle-workspace")
    assertTrue(dispatchedDuringGesture >= 2, "multiple cycle commands dispatch during continuous motion")

    advance(env, 41)
    local totalDelta = 0
    for _, record in ipairs(env.async) do
        if record.command:find("cycle-workspace", 1, true) then
            local delta = tonumber(record.command:match("'--delta' '(%-?%d+)'"))
            assertTrue(delta ~= nil, "cycle command carries numeric delta")
            totalDelta = totalDelta + delta
        end
    end
    assertEqual(totalDelta, 10, "all ten scroll steps are delivered across batches")
end)

test("switching backend_command resets mirror state and discards stale callbacks", function()
    local env = newEnvironment()
    env.noctalia.runStream = nil
    env.settings.backend_command = "niri-xmb-a"
    env.deferStatus = true
    env.deferSnapshots = true
    loadPlugin(env)
    update()

    assertEqual(#env.pendingStatus, 1, "backend A status in flight")
    assertEqual(#env.pendingSnapshots, 1, "backend A snapshot poll in flight")
    local statusA = env.pendingStatus[1]
    local snapshotA = env.pendingSnapshots[1]

    -- Switch to backend B while backend A's status and snapshot are still pending.
    env.settings.backend_command = "niri-xmb-b"
    env.statusStdout = '{"snapshot_mirror":"/run/backend-b.snapshot.json"}\n'
    env.deferStatus = false
    env.deferSnapshots = false
    env.deferReads = true
    onConfigChanged()

    assertEqual(#env.pendingReads, 1, "backend B reads its own mirror")
    assertEqual(env.pendingReads[1].path, "/run/backend-b.snapshot.json")
    local readB1 = env.pendingReads[1]

    -- Stale backend A callbacks must be discarded.
    statusA.callback({ exitCode = 0, stdout = '{"snapshot_mirror":"/run/backend-a.snapshot.json"}\n', stderr = "" })
    snapshotA.callback({
        exitCode = 0,
        stdout = json.encode(snapshot(9, 0, { activeWorkspace = 1, focusedWindow = 10 })),
        stderr = "",
    })
    update()
    assertFalse(containsKey(env.lastTree, "workspace-auto-1"), "stale backend A snapshot is discarded")

    -- Complete backend B's read and start a second in-flight read on backend B.
    readB1.callback(json.encode(snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20 })), nil)
    update()
    assertTrue(containsKey(env.lastTree, "workspace-auto-2"), "backend B snapshot applied")

    advance(env, 250)
    assertEqual(#env.pendingReads, 2, "backend B still uses backend B mirror")
    assertEqual(env.pendingReads[2].path, "/run/backend-b.snapshot.json")
    local readB2 = env.pendingReads[2]

    -- Switch to backend C while backend B's read is in flight.
    env.settings.backend_command = "niri-xmb-c"
    env.statusStdout = '{"snapshot_mirror":"/run/backend-c.snapshot.json"}\n'
    env.deferReads = false
    setMirror(env, snapshot(1, 0, { activeWorkspace = 3, focusedWindow = 30 }))
    onConfigChanged()
    update()
    assertEqual(env.reads[#env.reads].path, "/run/backend-c.snapshot.json", "backend C reads its own mirror")
    assertTrue(containsKey(env.lastTree, "workspace-auto-3"), "backend C snapshot applied")

    -- Late backend B error and success callbacks must not disturb backend C.
    local snapshotsBefore = countCommands(env, "'snapshot'")
    readB2.callback(nil, "old mirror vanished")
    readB2.callback(json.encode(snapshot(99, 0, { activeWorkspace = 2, focusedWindow = 20 })), nil)
    update()
    assertEqual(countCommands(env, "'snapshot'"), snapshotsBefore, "late backend B error does not spawn fallback")
    assertTrue(containsKey(env.lastTree, "workspace-auto-3"), "late backend B success does not overwrite backend C")
    advance(env, 250)
    assertEqual(env.reads[#env.reads].path, "/run/backend-c.snapshot.json", "backend C mirrorPath survived")
end)

test("hide_empty_workspaces hides inactive empty workspaces even with drag enabled", function()
    local env = newEnvironment()
    env.settings.hide_empty_workspaces = true
    env.settings.allow_drag = true
    local base = snapshot(1, 0, {
        activeWorkspace = 1,
        focusedWindow = nil,
        workspaceIds = { 1, 2, 3 },
        windowsByWorkspace = {
            [1] = {},
            [2] = {},
            [3] = { window(30, "occupied", false) },
        },
    })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    assertTrue(containsKey(env.lastTree, "workspace-empty-1"), "active empty workspace stays visible")
    assertFalse(containsKey(env.lastTree, "workspace-empty-2"), "inactive empty workspace is hidden")
    assertFalse(containsKey(env.lastTree, "workspace-auto-2"), "inactive empty workspace is not rendered")
    assertTrue(containsKey(env.lastTree, "workspace-auto-3"), "occupied inactive workspace stays visible")
end)

-- Run ------------------------------------------------------------------------

for _, case in ipairs(tests) do
    local ok, err = pcall(case.run)
    if ok then
        print("ok   " .. case.name)
    else
        failures = failures + 1
        print("FAIL " .. case.name)
        print("     " .. tostring(err))
    end
end

print(string.format("%d/%d tests passed", #tests - failures, #tests))
if failures > 0 then
    os.exit(1)
end
