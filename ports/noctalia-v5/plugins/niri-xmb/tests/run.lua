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

local function window(id, title, focused, floating, column, row)
    return {
        id = id,
        title = title or ("window " .. tostring(id)),
        app_id = "app" .. tostring(id),
        focused = focused or false,
        urgent = false,
        floating = floating or false,
        column = column,
        row = row,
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
        statusExitCode = 0,
        statusStdout = '{"snapshot_mirror":"/run/niri-xmb.snapshot.json"}\n',
        statusStderr = "",
        snapshotExitCode = 0,
        snapshotStdout = nil,
        snapshotStderr = "",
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
                        callback({
                            exitCode = env.statusExitCode,
                            stdout = env.statusStdout,
                            stderr = env.statusStderr,
                        })
                    end
                elseif commandText:find("'snapshot'", 1, true) then
                    if env.deferSnapshots then
                        env.pendingSnapshots[#env.pendingSnapshots + 1] = record
                    else
                        record.called = true
                        callback({
                            exitCode = env.snapshotExitCode,
                            stdout = env.snapshotStdout or "",
                            stderr = env.snapshotStderr,
                        })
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

-- Run update() at the interval the plugin last asked for, as the host timer does.
local function runHostTimer(env, duration)
    local stop = env.now + duration
    local ticks = 0
    while env.now + lastInterval(env) <= stop do
        env.now = env.now + lastInterval(env)
        update()
        ticks = ticks + 1
    end
    env.now = stop
    return ticks
end

test("a healthy stream stops ticking while nothing changes and wakes on input", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20 }))
    runHostTimer(env, 3000)

    local ticks = runHostTimer(env, 20000)
    assertTrue(ticks <= 25, "idle strip ticked " .. ticks .. " times in 20 seconds")

    emitSnapshot(env, snapshot(3, 0, { activeWorkspace = 3, focusedWindow = 30, title = "after idle" }))
    assertEqual(lastInterval(env), 16, "a frame wakes the strip before its next idle tick")
    assertFalse(findNode(env.lastTree, "window-10").tooltip == "after idle", "the frame waits for a tick")
    runHostTimer(env, 16)
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "after idle", "the frame shows on the first fast tick")

    runHostTimer(env, 5000)
    onScroll("vertical", 1, true)
    assertEqual(lastInterval(env), 16, "a wheel step wakes the strip")
    runHostTimer(env, 5000)
    emitConnectionLost(env)
    assertEqual(lastInterval(env), 250, "a lost stream starts polling at once")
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
    assertEqual(
        findNode(env.lastTree, "workspace-auto-3").fill,
        "surface_variant/0.52",
        "the older poll result was discarded"
    )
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

-- A7-01: terminal errors, non-JSON, unsupported hello, and stream_end detach callback
test("terminal stream shutdown fences late connection, hello, snapshot, and stream_end frames", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env)
    local liveGen2 = snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20, title = "live-gen-2" })
    setMirror(env, liveGen2)
    emitSnapshot(env, liveGen2)
    update()
    assertEqual(lastInterval(env), 16)

    local startsBefore = env.streamStarts
    local rendersBefore = env.renders
    emit(env, {
        type = "error",
        protocol = 1,
        code = "frame_too_large",
        message = "exceeds limit",
        retryable = false,
    })
    update()
    assertEqual(lastInterval(env), 250, "non-retryable error switches to polling interval")
    assertTrue(hasLog(env, "stream unavailable (frame_too_large"), "terminal error logged")

    -- Late frames on the detached callback must not revive streaming or spawn children.
    emitConnectionLost(env)
    emitHello(env)
    emitSnapshot(env, snapshot(3, 0, { activeWorkspace = 3, focusedWindow = 30, title = "late" }))
    emit(env, { type = "stream_end" })
    update()
    advance(env, 5000)
    assertEqual(lastInterval(env), 250, "late frames keep polling fallback active")
    assertEqual(env.streamStarts, startsBefore, "late stream_end does not relaunch after terminal error")
    assertRenderDelta(env, rendersBefore, 0, "late snapshot from detached stream is ignored")
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "live-gen-2", "state stayed at gen 2")

    -- Unsupported hello also detaches the stream callback permanently.
    local env2 = newEnvironment()
    setMirror(env2, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env2)
    update()
    emit(env2, { type = "hello", protocol = 99, schema = 1, instance = "future" })
    update()
    assertEqual(lastInterval(env2), 250, "unsupported hello falls back to polling")
    local starts2 = env2.streamStarts
    emitHello(env2)
    emitSnapshot(env2, snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20 }))
    emit(env2, { type = "stream_end" })
    advance(env2, 5000)
    assertEqual(lastInterval(env2), 250, "late frames after unsupported hello stay fenced")
    assertEqual(env2.streamStarts, starts2, "no relaunch after unsupported hello")

    -- Non-JSON line also detaches the stream callback permanently.
    local env3 = newEnvironment()
    setMirror(env3, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env3)
    update()
    env3.streamCallback("error: daemon busy")
    update()
    assertEqual(lastInterval(env3), 250)
    local starts3 = env3.streamStarts
    emitHello(env3)
    emit(env3, { type = "stream_end" })
    advance(env3, 5000)
    assertEqual(lastInterval(env3), 250, "late frames after non-JSON stay fenced")
    assertEqual(env3.streamStarts, starts3, "no relaunch after non-JSON")
end)

test("stream_end fences trailing frames on the ended stream callback", function()
    local env = newEnvironment()
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    emitHello(env, "instance-a")
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20, title = "live" }), "instance-a")
    update()

    local oldCallback = env.streamCallback
    emit(env, { type = "stream_end" })
    local rendersBefore = env.renders
    -- Late frame emitted on the ended callback before backoff finishes must be fenced.
    oldCallback(json.encode({
        type = "snapshot",
        protocol = 1,
        schema = 1,
        instance = "instance-a",
        generation = 3,
        snapshot = snapshot(3, 0, { activeWorkspace = 3, focusedWindow = 30, title = "ghost" }),
    }))
    update()
    assertRenderDelta(env, rendersBefore, 0, "trailing frame after stream_end is ignored")
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "live", "same-ms lagging mirror also did not roll back")
    assertEqual(lastInterval(env), 250, "ended stream stays in polling fallback until relaunch")
end)

-- A7-02: 30 s resync never rolls back newer stream state or wipes stream watermark
test("30s resync rejects lagging and identical mirror frames and preserves stream watermark", function()
    local env = newEnvironment()
    setMirror(env, snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20, title = "mirror-gen-2" }))
    loadPlugin(env)
    update()
    emitHello(env, "instance-a")
    emitSnapshot(env, snapshot(3, 0, { activeWorkspace = 3, focusedWindow = 30, title = "stream-gen-3" }), "instance-a", 1)
    update()
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "stream-gen-3")
    assertEqual(findNode(env.lastTree, "workspace-auto-3").fill, "surface_variant/0.52")

    -- Lagging mirror (gen 2) at 30 s resync must NOT roll back stream gen 3.
    local rendersBefore = env.renders
    local readsBefore = #env.reads
    advance(env, 30000)
    assertTrue(#env.reads > readsBefore, "30 s resync read the mirror")
    assertRenderDelta(env, rendersBefore, 0, "lagging mirror gen 2 does not re-render or roll back")
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "stream-gen-3", "stream gen 3 title survived")
    assertEqual(findNode(env.lastTree, "workspace-auto-3").fill, "surface_variant/0.52", "stream gen 3 workspace survived")

    -- Identical mirror (gen 3, rev 0) at next 30 s resync must NOT re-render.
    setMirror(env, snapshot(3, 0, { activeWorkspace = 3, focusedWindow = 30, title = "stream-gen-3" }))
    rendersBefore = env.renders
    advance(env, 30000)
    assertRenderDelta(env, rendersBefore, 0, "identical mirror tuple does not re-render every 30 s")

    -- Newer mirror (gen 4, e.g. oversized stream frame recovery) applies AND preserves (instance, epoch).
    setMirror(env, snapshot(4, 0, { activeWorkspace = 1, focusedWindow = 10, title = "mirror-gen-4" }))
    rendersBefore = env.renders
    advance(env, 30000)
    assertRenderDelta(env, rendersBefore, 1, "newer mirror gen 4 applies")
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "mirror-gen-4")

    -- Subsequent stale stream frame (lower gen in same epoch, or older epoch) must be rejected.
    rendersBefore = env.renders
    emitSnapshot(env, snapshot(3, 9, { activeWorkspace = 2, focusedWindow = 20, title = "stale-gen-3" }), "instance-a", 1)
    emitSnapshot(env, snapshot(99, 0, { activeWorkspace = 2, focusedWindow = 20, title = "stale-epoch-0" }), "instance-a", 0)
    update()
    assertRenderDelta(env, rendersBefore, 0, "preserved watermark rejects stale stream frames")
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "mirror-gen-4")

    -- Higher epoch or newer generation from stream still advances normally.
    rendersBefore = env.renders
    emitSnapshot(env, snapshot(1, 0, { activeWorkspace = 2, focusedWindow = 20, title = "epoch-2" }), "instance-a", 2)
    update()
    assertRenderDelta(env, rendersBefore, 1, "higher epoch advances past mirror watermark")
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "epoch-2")
end)

-- A7-04: allow_column_join preserves left/right edge direction and reconciles join or fallback
test("allow_column_join preserves edge direction and reconciles joined or edge-inserted outcomes", function()
    local env = newEnvironment()
    env.settings.allow_column_join = true
    local base = snapshot(1, 0, {
        activeWorkspace = 1,
        focusedWindow = 10,
        workspaceIds = { 1, 2 },
        windowsByWorkspace = {
            [1] = {
                window(10, "col1", true, false, 1, 1),
                window(11, "col2", false, false, 2, 1),
            },
            [2] = {
                window(20, "other", false, false, 1, 1),
            },
        },
    })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    local before11 = findNode(env.lastTree, "before-11")
    local after11 = findNode(env.lastTree, "after-11")
    assertEqual(before11.value, "1|11|0.4", "before marker stays in [1/3, 2/3] and < 0.5")
    assertEqual(after11.value, "1|11|0.6", "after marker stays in [1/3, 2/3] and >= 0.5")

    -- Dropping on before-11 optimistically places window 20 BEFORE window 11 (not after).
    before11.onDrop("20", before11.value, 10, 10)
    local dropCmd = lastCommand(env, "'drop'")
    assertTrue(dropCmd.command:find("'--fraction' '0.4'", 1, true) ~= nil, "CLI receives 0.4")
    local row = findNode(findNode(env.lastTree, "workspace-auto-1"), "windows")
    local order = {}
    for index, child in ipairs(row.children) do
        order[child.key] = index
    end
    assertTrue(order["window-20"] < order["window-11"], "0.4 previews before target")

    -- Confirming with a joined column (same column as window 11) clears pendingDrop immediately.
    local joined = snapshot(2, 0, {
        activeWorkspace = 1,
        focusedWindow = 20,
        workspaceIds = { 1, 2 },
        windowsByWorkspace = {
            [1] = {
                window(10, "col1", false, false, 1, 1),
                window(11, "col2-top", false, false, 2, 1),
                window(20, "col2-joined", true, false, 2, 2),
            },
            [2] = {},
        },
    })
    emitSnapshot(env, joined)
    update()
    assertEqual(findNode(env.lastTree, "window-20").tooltip, "col2-joined", "joined snapshot confirmed pendingDrop")

    -- When daemon has join disabled, 0.4 falls back to left-edge insert and still confirms immediately.
    local before10 = findNode(env.lastTree, "before-10")
    before10.onDrop("20", before10.value, 10, 10)
    local leftInserted = snapshot(3, 0, {
        activeWorkspace = 1,
        focusedWindow = 20,
        workspaceIds = { 1, 2 },
        windowsByWorkspace = {
            [1] = {
                window(20, "left-of-10", true, false, 1, 1),
                window(10, "col1", false, false, 2, 1),
                window(11, "col2-top", false, false, 3, 1),
            },
            [2] = {},
        },
    })
    emitSnapshot(env, leftInserted)
    update()
    assertEqual(findNode(env.lastTree, "window-20").tooltip, "left-of-10", "left-edge fallback confirmed pendingDrop")
end)

-- A7-05: stderr-only CLI failure when stdout is empty, and stdout-only on snapshot failure
test("stderr-only CLI failures and stdout-only snapshot failures surface real error text", function()
    local env = newEnvironment()
    local base = snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    -- Focus window with empty stdout and non-empty stderr.
    findNode(env.lastTree, "window-11").onClick()
    lastCommand(env, "focus-window").callback({ exitCode = 1, stdout = "", stderr = "socket connect refused\n" })
    assertTrue(hasLog(env, "window focus failed: socket connect refused"), "focus surfaces stderr when stdout is empty")

    -- Cycle with empty stdout and non-empty stderr.
    onScroll("vertical", 1, true)
    advance(env, 41)
    lastCommand(env, "cycle-workspace").callback({ exitCode = 1, stdout = "  \n", stderr = "daemon not running\n" })
    assertTrue(hasLog(env, "workspace cycle failed: daemon not running"), "cycle surfaces stderr when stdout is blank")

    -- Drop with empty stdout and non-empty stderr.
    findNode(env.lastTree, "workspace-auto-2").onDrop("10", "2|0|0.5", 10, 10)
    lastCommand(env, "'drop'").callback({ exitCode = 1, stdout = "", stderr = "ipc timeout\n" })
    assertTrue(hasLog(env, "response=ipc timeout"), "drop logs stderr instead of (empty)")

    -- Exit code 0 with empty stdout and stderr starting with error: is still detected as failure.
    findNode(env.lastTree, "workspace-auto-2").onDrop("10", "2|0|0.5", 10, 10)
    lastCommand(env, "'drop'").callback({ exitCode = 0, stdout = "", stderr = "error: rejected on stderr\n" })
    assertTrue(hasLog(env, "response=error: rejected on stderr"), "actionFailed checks stderr when stdout is empty")

    -- Inverse: pollByProcess non-zero exit with empty stderr and stdout error text.
    local env2 = newEnvironment()
    env2.noctalia.runStream = nil
    env2.statusExitCode = 1
    env2.snapshotExitCode = 1
    env2.snapshotStdout = "error: daemon busy\n"
    env2.snapshotStderr = ""
    loadPlugin(env2)
    update()
    assertTrue(hasLog(env2, "niri-xmb snapshot failed: error: daemon busy"), "pollByProcess falls back to stdout when stderr is empty")
end)

-- A7-06: forced poll supersedes in-flight pre-action poll
test("forced poll supersedes an in-flight pre-action poll instead of being dropped", function()
    local env = newEnvironment()
    local base = snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10, title = "pre-drop" })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    -- Start a deferred resync poll before the drop finishes.
    env.deferReads = true
    advance(env, 30000)
    assertEqual(#env.pendingReads, 1, "pre-drop poll is in flight")
    local preDropPoll = env.pendingReads[1]

    -- Perform a drop and complete it while preDropPoll is still in flight.
    findNode(env.lastTree, "workspace-auto-2").onDrop("10", "2|0|0.5", 10, 10)
    local dropCmd = lastCommand(env, "'drop'")
    dropCmd.callback({ exitCode = 0, stdout = "ok\n", stderr = "" })
    assertEqual(#env.pendingReads, 2, "finishDrop forced poll was not dropped")
    local postDropPoll = env.pendingReads[2]

    -- Post-drop poll returns generation 2; late pre-drop poll returns generation 1.
    postDropPoll.callback(json.encode(snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 10, title = "post-drop" })), nil)
    update()
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "post-drop", "forced post-drop poll applied")

    local rendersBefore = env.renders
    preDropPoll.callback(json.encode(base), nil)
    update()
    assertRenderDelta(env, rendersBefore, 0, "superseded pre-drop poll is discarded")
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "post-drop", "post-drop state survived")
end)

-- A7-07: startup before daemon discovers mirror path once stream becomes healthy
test("startup before daemon learns mirror path when stream becomes healthy and enables 30s resync", function()
    local env = newEnvironment()
    env.statusExitCode = 1
    env.statusStdout = ""
    env.statusStderr = "daemon not running"
    env.snapshotExitCode = 1
    env.snapshotStdout = ""
    env.snapshotStderr = "daemon not running"
    loadPlugin(env)
    update()
    assertEqual(#env.reads, 0, "no mirror read before daemon exists")
    local statusBefore = countCommands(env, "'status'")

    -- Daemon starts up and stream delivers hello + snapshot.
    env.statusExitCode = 0
    env.statusStdout = '{"snapshot_mirror":"/run/niri-xmb.snapshot.json"}\n'
    env.statusStderr = ""
    setMirror(env, snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20, title = "resynced" }))
    emitHello(env)
    emitSnapshot(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10, title = "initial" }))
    update()
    assertTrue(countCommands(env, "'status'") > statusBefore, "stream becoming healthy discovers mirror path")

    -- 30 s resync now reads the learned mirror path and recovers missed gen 2.
    local readsBefore = #env.reads
    advance(env, 30000)
    assertTrue(#env.reads > readsBefore, "30 s resync is active after late daemon startup")
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "resynced", "30 s resync recovered missed update")
end)

test("dropped status callback expires via mirrorLearnDeadline so mirror discovery recovers", function()
    local env = newEnvironment()
    env.noctalia.runStream = nil
    env.deferStatus = true
    env.snapshotStdout = json.encode(snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()
    assertEqual(#env.pendingStatus, 1, "initial status call hangs")

    -- Advance past MIRROR_LEARN_TIMEOUT_MS (5000 ms); a fresh status call is issued.
    env.deferStatus = false
    setMirror(env, snapshot(2, 0, { activeWorkspace = 2, focusedWindow = 20 }))
    advance(env, 5000)
    assertEqual(countCommands(env, "'status'"), 2, "hung status call timed out and retried")
    assertTrue(#env.reads >= 1, "mirror path learned after retry")
end)

-- A7-08: dropErrorUntil warning glyph clears on an idle desktop
test("drop error glyph clears automatically after 2500ms on an idle desktop", function()
    local env = newEnvironment()
    local base = snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    findNode(env.lastTree, "workspace-auto-2").onDrop("10", "2|0|0.5", 10, 10)
    lastCommand(env, "'drop'").callback({ exitCode = 1, stdout = "", stderr = "rejected\n" })
    assertTrue(containsKey(env.lastTree, "drop-error"), "error glyph appears on failure")

    advance(env, 2400)
    assertTrue(containsKey(env.lastTree, "drop-error"), "error glyph stays visible before 2500ms")

    advance(env, 100)
    assertFalse(containsKey(env.lastTree, "drop-error"), "error glyph clears on idle desktop at expiry")
end)

-- A7-09: stacked columns, same-workspace canvas drops, and cross-output onSourceDrop
test("pendingDropMatches handles multi-row columns and same-workspace canvas drops", function()
    local env = newEnvironment()
    local base = snapshot(1, 0, {
        activeWorkspace = 1,
        focusedWindow = 10,
        workspaceIds = { 1, 2 },
        windowsByWorkspace = {
            [1] = {
                window(10, "c1-r1", true, false, 1, 1),
                window(11, "c1-r2", false, false, 1, 2),
                window(12, "c2-r1", false, false, 2, 1),
            },
            [2] = {
                window(20, "src", false, false, 1, 1),
            },
        },
    })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    -- Drag window 20 after window 10 (in stacked column 1); new column 2 separates flat indices.
    findNode(env.lastTree, "before-10").onDrop("20", "1|10|0.75", 10, 10)
    local afterStacked = snapshot(2, 0, {
        activeWorkspace = 1,
        focusedWindow = 20,
        workspaceIds = { 1, 2 },
        windowsByWorkspace = {
            [1] = {
                window(10, "c1-r1", false, false, 1, 1),
                window(11, "c1-r2", false, false, 1, 2),
                window(20, "moved-col2", true, false, 2, 1),
                window(12, "c3-r1", false, false, 3, 1),
            },
            [2] = {},
        },
    })
    emitSnapshot(env, afterStacked)
    update()
    assertEqual(findNode(env.lastTree, "window-20").tooltip, "moved-col2", "stacked column drop confirmed via column rank")

    -- Same-workspace workspace-pill drop (targetWindowId == 0) does not prematurely match pre-drop order.
    findNode(env.lastTree, "workspace-auto-1").onDrop("10", "1|0|0.5", 10, 10)
    -- Pre-drop unrelated title update where window 10 is still at the start must not revert preview.
    local preDropUpdate = snapshot(3, 0, {
        activeWorkspace = 1,
        focusedWindow = 20,
        workspaceIds = { 1, 2 },
        windowsByWorkspace = {
            [1] = {
                window(10, "still-first", false, false, 1, 1),
                window(11, "c1-r2", false, false, 1, 2),
                window(20, "moved-col2", true, false, 2, 1),
                window(12, "c3-r1", false, false, 3, 1),
            },
            [2] = {},
        },
    })
    emitSnapshot(env, preDropUpdate)
    update()
    local row = findNode(findNode(env.lastTree, "workspace-auto-1"), "windows")
    local lastWinKey
    for _, child in ipairs(row.children) do
        if child.key:find("^window%-") then
            lastWinKey = child.key
        end
    end
    assertEqual(lastWinKey, "window-10", "pre-drop snapshot did not revert same-workspace canvas preview")

    -- Confirmed snapshot with window 10 at the trailing tiled position clears pendingDrop.
    local confirmedTail = snapshot(4, 0, {
        activeWorkspace = 1,
        focusedWindow = 10,
        workspaceIds = { 1, 2 },
        windowsByWorkspace = {
            [1] = {
                window(11, "c1-r1", false, false, 1, 1),
                window(20, "c2-r1", false, false, 2, 1),
                window(12, "c3-r1", false, false, 3, 1),
                window(10, "confirmed-tail", true, false, 4, 1),
            },
            [2] = {},
        },
    })
    emitSnapshot(env, confirmedTail)
    update()
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "confirmed-tail", "trailing position confirmed canvas drop")
end)

test("cross-output onSourceDrop yields immediately to newer generations and expires promptly on failure", function()
    local function twoOutputSnapshot(generation, win10InWs1, title10)
        return {
            generation = generation,
            content_revision = 0,
            focused_window = 10,
            outputs = {
                {
                    name = "eDP-1",
                    x = 0,
                    y = 0,
                    width = 1920,
                    height = 1080,
                    workspaces = {
                        {
                            id = 1,
                            name = "1",
                            active = true,
                            active_window = win10InWs1 and 10 or nil,
                            windows = win10InWs1 and { window(10, title10 or "alpha", true, false, 1, 1) } or {},
                        },
                    },
                },
                {
                    name = "DP-1",
                    x = 1920,
                    y = 0,
                    width = 1920,
                    height = 1080,
                    workspaces = {
                        {
                            id = 2,
                            name = "2",
                            active = true,
                            active_window = 20,
                            windows = win10InWs1
                                and { window(20, "beta", false, false, 1, 1) }
                                or { window(20, "beta", false, false, 1, 1), window(10, title10 or "alpha", true, false, 2, 1) },
                        },
                    },
                },
            },
        }
    end

    local env = newEnvironment()
    local base = twoOutputSnapshot(1, true, "alpha-v1")
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    -- Dragging window 10 to DP-1 triggers onDragEnd (onSourceDrop) on eDP-1.
    local win10Node = findNode(env.lastTree, "window-10")
    win10Node.onDragEnd("10", "2|20|0.75", 0, 0)
    assertFalse(containsKey(env.lastTree, "window-10"), "source widget optimistically hides moved window")

    -- Any newer authoritative generation supersedes source-only preview immediately (no 3s freeze).
    emitSnapshot(env, twoOutputSnapshot(2, true, "alpha-v2"))
    update()
    assertTrue(containsKey(env.lastTree, "window-10"), "newer generation immediately ended source-only preview")
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "alpha-v2")

    -- Silent failure with no new generation expires in 600ms (not 3000ms) and restores canonical state.
    env.deferReads = true
    findNode(env.lastTree, "window-10").onDragEnd("10", "2|20|0.75", 0, 0)
    assertFalse(containsKey(env.lastTree, "window-10"), "source preview active again")
    advance(env, 601)
    assertTrue(containsKey(env.lastTree, "window-10"), "source-only preview rolled back cleanly at 600ms")
end)

-- A7-10: onConfigChanged clears stale drop/error/hover state and preserves streamLaunches cap
test("onConfigChanged clears stale drop, error, and hover state and enforces stream launch cap across backend edits", function()
    local env = newEnvironment()
    local base = snapshot(1, 0, {
        activeWorkspace = 1,
        focusedWindow = 10,
        workspaceIds = { 1, 2 },
        windowsByWorkspace = {
            [1] = { window(10, "alpha", true), window(11, "beta", false) },
            [2] = { window(20, "gamma", false) },
        },
    })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    -- Activate hover, drop error, and an optimistic pending drop.
    findNode(env.lastTree, "window-11").onHover("true")
    assertEqual(findNode(env.lastTree, "window-11").fill, "on_surface/0.10", "hover highlight active")
    findNode(env.lastTree, "workspace-auto-2").onDrop("10", "2|0|0.5", 10, 10)
    lastCommand(env, "'drop'").callback({ exitCode = 1, stdout = "", stderr = "rejected\n" })
    assertTrue(containsKey(env.lastTree, "drop-error"), "drop error active")
    findNode(env.lastTree, "workspace-auto-2").onDrop("10", "2|0|0.5", 10, 10)

    -- Config change clears hover, drop error, and pendingDrop, restoring canonical order.
    onConfigChanged()
    assertFalse(containsKey(env.lastTree, "drop-error"), "config change cleared drop error")
    assertEqual(findNode(env.lastTree, "window-11").fill, "#00000000", "config change cleared hover")
    assertTrue(findNode(findNode(env.lastTree, "workspace-auto-1"), "window-10") ~= nil, "canonical order restored")

    -- Incoming snapshots are no longer blocked by the old pendingDrop.
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 1, focusedWindow = 11, title = "after-config" }))
    update()
    assertEqual(findNode(env.lastTree, "window-10").tooltip, "after-config", "snapshot accepted immediately")

    -- Repeated backend_command switches must NOT reset streamLaunches past STREAM_MAX_LAUNCHES (3).
    assertEqual(env.streamStarts, 1, "initial stream launch")
    env.settings.backend_command = "niri-xmb-2"
    onConfigChanged()
    assertEqual(env.streamStarts, 2, "second launch on backend switch")
    env.settings.backend_command = "niri-xmb-3"
    onConfigChanged()
    assertEqual(env.streamStarts, 3, "third launch reaches STREAM_MAX_LAUNCHES")
    env.settings.backend_command = "niri-xmb-4"
    onConfigChanged()
    assertEqual(env.streamStarts, 3, "fourth backend switch respects STREAM_MAX_LAUNCHES cap")
    assertEqual(lastInterval(env), 250, "cap switches to polling fallback")
end)

-- A7-11: update() applies queued confirming frames before expiring intents and updates tick interval immediately
test("update applies queued confirming frame before expiring intents and adjusts tick interval on same tick", function()
    local env = newEnvironment()
    local base = snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    -- Queue focus intent, then deliver confirming snapshot before deadline, then tick past deadline.
    findNode(env.lastTree, "window-11").onClick()
    env.now = env.now + 1900
    emitSnapshot(env, snapshot(2, 0, { activeWorkspace = 1, focusedWindow = 11 }))
    local readsBefore = #env.reads
    env.now = env.now + 200
    update()
    assertFalse(hasLog(env, "focus was not confirmed"), "queued confirming frame applied before expiry")
    assertEqual(#env.reads, readsBefore, "no redundant forced poll on confirmed focus")

    -- Same for wheel cycle intent.
    onScroll("vertical", 1, true)
    advance(env, 41)
    env.now = env.now + 1900
    emitSnapshot(env, snapshot(3, 0, { activeWorkspace = 2, focusedWindow = 11 }))
    readsBefore = #env.reads
    env.now = env.now + 200
    update()
    assertFalse(hasLog(env, "workspace cycle was not confirmed"), "queued cycle frame applied before expiry")
    assertEqual(#env.reads, readsBefore, "no redundant forced poll on confirmed cycle")

    -- manageStream transitioning connecting -> retrying updates tick interval on the very same tick.
    local env2 = newEnvironment()
    setMirror(env2, base)
    loadPlugin(env2)
    update()
    assertEqual(lastInterval(env2), 16, "connecting uses fast tick")
    advance(env2, 1600)
    assertEqual(lastInterval(env2), 250, "retrying switches to poll interval on the same tick")
    advance(env2, 2100)
    assertEqual(lastInterval(env2), 16, "relaunch switches back to fast tick on the same tick")
end)

-- A7-13: IEEE-754 10 * 0.1 touchpad accumulation and prompt scroll flush in polling fallback
test("ten 0.1 touchpad deltas trigger on the tenth event and polling fallback tightens tick for flush", function()
    local env = scrollEnvironment()
    for _ = 1, 9 do
        onScroll("vertical", 0.1, false)
    end
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 0, "nine 0.1 deltas stay below one step")

    onScroll("vertical", 0.1, false)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 1, "tenth 0.1 delta triggers despite IEEE-754 rounding")
    assertCycleDelta(env, "cycle-workspace", 1)

    -- 0.3 + 0.3 + 0.3 + 0.1 also sums to 0.99999999999999989 in binary64.
    onScroll("horizontal", 0.3, true)
    onScroll("horizontal", 0.3, false)
    onScroll("horizontal", 0.3, false)
    onScroll("horizontal", 0.1, false)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-window"), 1, "0.3*3 + 0.1 triggers cleanly")
    assertCycleDelta(env, "cycle-window", 1)

    -- Polling fallback with slow poll_interval_ms still flushes scroll promptly via 16ms tick.
    local env2 = newEnvironment()
    env2.noctalia.runStream = nil
    env2.settings.poll_interval_ms = 2000
    setMirror(env2, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env2)
    update()
    assertEqual(lastInterval(env2), 2000, "idle polling fallback uses 2000ms")

    onScroll("vertical", 1, true)
    assertEqual(lastInterval(env2), 16, "armed scroll flush immediately tightens tick to 16ms")
    advance(env2, 41)
    assertEqual(countCommands(env2, "cycle-workspace"), 1, "scroll flushed after 41ms, not 2000ms")
    assertEqual(lastInterval(env2), 2000, "poll interval restored on the flush tick")
end)

-- A7-19: tooltips stay present when allow_drag = false and hover leave only clears matching window
test("tooltips remain when allow_drag is false and hover leave matches window id", function()
    local env = newEnvironment()
    env.settings.allow_drag = false
    local base = snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10, title = "editor" })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    local win10 = findNode(env.lastTree, "window-10")
    local win11 = findNode(env.lastTree, "window-11")
    assertEqual(win10.tooltip, "editor", "tooltip stays present with allow_drag = false")
    assertEqual(win11.tooltip, "beta", "second window keeps tooltip with allow_drag = false")

    -- Enter window 10, then enter window 11, then receive stale leave for window 10.
    win10.onHover("true")
    findNode(env.lastTree, "window-11").onHover("true")
    assertEqual(findNode(env.lastTree, "window-11").fill, "on_surface/0.10", "window 11 is hovered")

    local rendersBefore = env.renders
    findNode(env.lastTree, "window-10").onHover("false")
    assertRenderDelta(env, rendersBefore, 0, "stale leave from window 10 does not repaint")
    assertEqual(findNode(env.lastTree, "window-11").fill, "on_surface/0.10", "window 11 hover survived")

    findNode(env.lastTree, "window-11").onHover("false")
    assertEqual(findNode(env.lastTree, "window-11").fill, "#00000000", "matching leave clears window 11 hover")
end)

-- A7-21: canonical snapshot rollback on failure/expiry and independent floating drop tokens
test("failed or expired optimistic drop restores canonical order immediately even without daemon", function()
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

    -- Freeze reads so no async poll completes after failure or expiry.
    env.deferReads = true
    findNode(env.lastTree, "workspace-auto-2").onDrop("10", "2|0|0.5", 10, 10)
    assertTrue(findNode(findNode(env.lastTree, "workspace-auto-2"), "window-10") ~= nil, "optimistic preview moved window 10")

    -- Failure restores canonical order immediately without waiting for poll.
    lastCommand(env, "'drop'").callback({ exitCode = 1, stdout = "", stderr = "daemon down\n" })
    assertTrue(findNode(findNode(env.lastTree, "workspace-auto-1"), "window-10") ~= nil, "canonical order restored on failure")
    assertTrue(findNode(findNode(env.lastTree, "workspace-auto-2"), "window-10") == nil, "preview removed from workspace 2")

    -- Expiry also restores canonical order immediately without waiting for poll.
    findNode(env.lastTree, "workspace-auto-2").onDrop("10", "2|0|0.5", 10, 10)
    assertTrue(findNode(findNode(env.lastTree, "workspace-auto-2"), "window-10") ~= nil, "second preview active")
    advance(env, 3001)
    assertTrue(findNode(findNode(env.lastTree, "workspace-auto-1"), "window-10") ~= nil, "canonical order restored on expiry")
    assertTrue(findNode(findNode(env.lastTree, "workspace-auto-2"), "window-10") == nil, "expired preview removed")
end)

test("floating drop completion is not swallowed by an active tiled pendingDrop", function()
    local env = newEnvironment()
    local base = snapshot(1, 0, {
        activeWorkspace = 1,
        focusedWindow = 10,
        workspaceIds = { 1, 2 },
        windowsByWorkspace = {
            [1] = {
                window(10, "tiled-a", true, false),
                window(11, "float-b", false, true),
            },
            [2] = {
                window(20, "tiled-c", false, false),
            },
        },
    })
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    -- First drop: tiled window 10 -> workspace 2 (creates pendingDrop).
    findNode(env.lastTree, "workspace-auto-2").onDrop("10", "2|0|0.5", 10, 10)
    local tiledDrop = lastCommand(env, "'drop'")
    assertTrue(tiledDrop ~= nil, "tiled drop dispatched")

    -- Second drop while first is pending: floating window 11 -> workspace 2 (skips optimistic preview).
    findNode(env.lastTree, "workspace-auto-2").onDrop("11", "2|0|0.5", 10, 10)
    local floatDrop = lastCommand(env, "'drop'")
    assertTrue(floatDrop ~= tiledDrop, "floating drop dispatched independently")

    -- Floating drop failure must NOT be swallowed by the earlier tiled pendingDrop.
    local readsBefore = #env.reads
    floatDrop.callback({ exitCode = 1, stdout = "", stderr = "floating move rejected\n" })
    assertTrue(hasLog(env, "response=floating move rejected"), "floating drop failure was logged")
    assertTrue(containsKey(env.lastTree, "drop-error"), "floating drop failure showed error glyph")
    assertTrue(#env.reads > readsBefore, "floating drop failure triggered canonical refresh")
end)

test("unset group_opacity defaults to 0.95 matching plugin.toml", function()
    local manifestPath = scriptDir .. "/../plugin.toml"
    local manifestFile = assert(io.open(manifestPath, "r"), "plugin.toml readable")
    local manifest = manifestFile:read("*a")
    manifestFile:close()
    local declaredDefault = manifest:match('key%s*=%s*"group_opacity".-default%s*=%s*([%d%.]+)')
    assertEqual(tonumber(declaredDefault), 0.95, "plugin.toml declares group_opacity default 0.95")

    local env = newEnvironment()
    env.settings.group_opacity = nil
    setMirror(env, snapshot(1, 0, { activeWorkspace = 1, focusedWindow = 10 }))
    loadPlugin(env)
    update()

    assertEqual(findNode(env.lastTree, "workspace-auto-1").opacity, 1.0, "active workspace opacity is 1.0")
    assertEqual(findNode(env.lastTree, "workspace-auto-2").opacity, 0.95, "inactive workspace defaults to 0.95 opacity")
end)

test("hide_empty_workspaces keeps urgent and focused empty workspaces visible", function()
    local env = newEnvironment()
    env.settings.hide_empty_workspaces = true
    local base = snapshot(1, 0, {
        activeWorkspace = 1,
        focusedWindow = 10,
        workspaceIds = { 1, 2, 3, 4 },
        windowsByWorkspace = {
            [1] = { window(10, "alpha", true) },
            [2] = {},
            [3] = {},
            [4] = {},
        },
    })
    -- Workspace 2: idle empty (hidden); 3: urgent empty (visible); 4: focused empty (visible).
    base.outputs[1].workspaces[3].urgent = true
    base.outputs[1].workspaces[4].focused = true
    setMirror(env, base)
    loadPlugin(env)
    update()
    emitHello(env)
    emitSnapshot(env, base)
    update()

    assertTrue(findNode(env.lastTree, "workspace-auto-1") ~= nil, "occupied workspace stays visible")
    assertTrue(findNode(env.lastTree, "workspace-empty-2") == nil, "idle empty workspace is hidden")
    assertTrue(findNode(env.lastTree, "workspace-empty-3") ~= nil, "urgent empty workspace stays visible")
    assertTrue(findNode(env.lastTree, "workspace-empty-4") ~= nil, "focused empty workspace stays visible")
end)

test("poll and mirror JSON decode errors are caught without crashing callbacks", function()
    -- Mirror read throwing inside json.decode logs once cleanly.
    local env = newEnvironment()
    env.noctalia.runStream = nil
    env.mirrorContents = "{corrupt"
    local origDecode = env.noctalia.json.decode
    env.noctalia.json.decode = function(raw)
        if raw == "{corrupt" then
            error("unexpected token")
        end
        return origDecode(raw)
    end
    loadPlugin(env)
    update()
    assertTrue(hasLog(env, "niri-xmb snapshot JSON failed: "), "mirror decode error logged cleanly")

    -- Process snapshot fallback throwing inside json.decode logs once cleanly.
    local env2 = newEnvironment()
    env2.noctalia.runStream = nil
    env2.noctalia.readFileAsync = nil
    env2.snapshotStdout = "{corrupt"
    env2.noctalia.json.decode = function(raw)
        if raw == "{corrupt" then
            error("bad snapshot json")
        end
        return origDecode(raw)
    end
    loadPlugin(env2)
    update()
    assertTrue(hasLog(env2, "niri-xmb snapshot JSON failed: "), "process poll decode error logged cleanly")
end)

test("scroll cycle skips command dispatch when target output is unknown", function()
    local env = newEnvironment()
    env.settings.target_output = ""
    env.outputName = nil
    env.focusedOutput = nil
    env.barWidget.outputName = function()
        return nil
    end
    env.noctalia.focusedOutputName = function()
        return nil
    end
    loadPlugin(env)
    update()
    onScroll("vertical", 1, true)
    advance(env, 41)
    assertEqual(countCommands(env, "cycle-workspace"), 0, "empty target output must not dispatch cycle-workspace")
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
