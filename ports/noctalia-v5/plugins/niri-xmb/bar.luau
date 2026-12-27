local STREAM_PROTOCOL = 1
local STREAM_SCHEMA = 1
-- Stream frames are applied on update ticks so an event burst collapses to
-- one render. A fast tick keeps that latency near a display frame while
-- something is happening; an unchanged desktop drops to the idle tick, and the
-- next frame or input raises it again. The polling fallback uses the
-- configured interval instead.
local STREAM_TICK_MS = 16
local STREAM_IDLE_TICK_MS = 1000
local STREAM_ACTIVE_MS = 1000
local STREAM_START_TIMEOUT_MS = 1500
local STREAM_SNAPSHOT_TIMEOUT_MS = 3000
local STREAM_RETRY_MIN_MS = 2000
local STREAM_RETRY_MAX_MS = 30000
-- One entry runtime gets a few chances to establish a stream. Every launch
-- that ends without a frame leaves a dead child behind, and Noctalia bounds
-- each host to four live stream children.
local STREAM_MAX_LAUNCHES = 3
-- Noctalia drops a runStream line above 64 KiB, while the daemon allows
-- 256 KiB frames. A low-frequency mirror read recovers from a dropped frame
-- or a stream child that died without an exit callback.
local STREAM_RESYNC_MS = 30000
local FOCUS_INTENT_TIMEOUT_MS = 2000
local CYCLE_INTENT_TIMEOUT_MS = 2000
local CYCLE_INTENT_MAX_MS = 4000
local DROP_INTENT_TIMEOUT_MS = 3000
local SOURCE_DROP_GRACE_MS = 600
local MIRROR_LEARN_TIMEOUT_MS = 5000
-- The host reports whole logical steps for a wheel and sub-step deltas for a
-- touchpad. Accumulate one host step before dispatching a fractional move;
-- one callback can add at most one such step.
local FRACTIONAL_SCROLL_STEP = 1.0
local SCROLL_STEP_EPSILON = 1e-6

local state = {
    snapshot = nil,
    -- Last authoritative snapshot from stream or poll, never mutated by
    -- optimistic drop previews so failure or expiry rolls back immediately.
    canonicalSnapshot = nil,
    -- Last applied snapshot identity. Stream frames carry a daemon instance,
    -- so freshness is comparable within one daemon run. Poll results carry no
    -- instance and preserve the stream watermark while advancing on a healthy
    -- stream.
    lastFrame = nil,
    -- Newest decoded frame not yet applied. Stream and poll callbacks only
    -- replace this slot; update() applies at most one frame and renders once.
    pendingFrame = nil,
    renderPending = false,
    icons = {},
    iconRetryAt = {},
    -- appIconPath can scan desktop entries and the icon theme. Keep those
    -- lookups out of render callbacks and spread them across update ticks so
    -- a window-heavy output cannot exhaust Noctalia's callback CPU budget.
    iconQueue = {},
    iconQueued = {},
    iconQueueHead = 1,
    iconRenderPending = false,
    hoveredWindowId = nil,
    pendingDrop = nil,
    activeDropToken = nil,
    dropErrorUntil = nil,
    -- Inputs that were dispatched but are not yet visible in the authoritative
    -- snapshot. They never drive rendering; they only bound how long the
    -- widget keeps treating its last state as transitional.
    intentSeq = 0,
    pendingFocus = nil,
    pendingCycle = { workspace = nil, window = nil },
    -- Set while the one-off `status` call that learns the mirror path is
    -- outstanding, so ticks in between do not pile up more of them.
    learningMirror = false,
    mirrorLearnDeadline = nil,
    mirrorLearnSeq = 0,
    nextMirrorLearnAt = nil,
    -- Path of the daemon's snapshot mirror, learned once from `status`.
    mirrorPath = nil,
    -- When the in-flight poll must be considered lost. Without this a
    -- callback that never fires leaves `polling` true and freezes the widget.
    polling = false,
    activePollSeq = nil,
    pollDeadline = nil,
    pollSeq = 0,
    lastPollResultSeq = 0,
    forcePollPending = false,
    nextPollAt = nil,
    backendGeneration = 0,
    activeBackend = nil,
    -- Native stream state: idle | connecting | awaiting | reconnecting |
    -- healthy | stalled | retrying | unavailable.
    streamMode = "idle",
    streamGeneration = 0,
    streamLaunches = 0,
    streamNextAttemptAt = nil,
    streamFrameDeadline = nil,
    streamInstance = nil,
    streamBackend = nil,
    streamLastFrameAt = nil,
    streamFrameSeq = 0,
    streamResyncAt = nil,
    tickIntervalMs = nil,
    -- Until when a healthy stream keeps the fast tick after the last activity.
    activeUntil = 0,
    logged = {},
    -- Coalesced wheel steps waiting to be sent, per axis.
    pendingScroll = { vertical = 0, horizontal = 0 },
    -- Sub-step continuous deltas, kept separate so a touchpad frame cannot
    -- become a whole workspace step by itself.
    scrollRemainder = { vertical = 0, horizontal = 0 },
    scrollFlushAt = nil,
}

local render
local poll
local applyTickInterval
local wakeTicks
local learnMirrorPath
local nextIntentToken
local beginFocusIntent
local beginCycleIntent

local function config(key, fallback)
    local value = noctalia.getConfig(key)
    if value == nil then
        return fallback
    end
    return value
end

local function idString(value)
    return string.format("%.0f", value or 0)
end

local function shellQuote(value)
    local text = tostring(value or "")
    return "'" .. string.gsub(text, "'", "'\"'\"'") .. "'"
end

local function backend()
    return tostring(config("backend_command", "niri-xmb"))
end

state.activeBackend = backend()

local function command(arguments)
    local parts = { shellQuote(backend()) }
    for _, argument in ipairs(arguments or {}) do
        table.insert(parts, shellQuote(argument))
    end
    return table.concat(parts, " ")
end

local function finiteNumber(value)
    local number = tonumber(value)
    if number == nil or number ~= number or number == math.huge or number == -math.huge then
        return nil
    end
    return number
end

local function positiveId(value)
    local number = finiteNumber(value)
    if number == nil or number <= 0 or number ~= math.floor(number) then
        return nil
    end
    return number
end

local function optionalId(value)
    local number = finiteNumber(value)
    if number == nil or number < 0 or number ~= math.floor(number) then
        return nil
    end
    return number
end

local function nonNegativeInteger(value)
    local number = finiteNumber(value)
    if number == nil or number < 0 or number ~= math.floor(number) then
        return nil
    end
    return number
end

local function pollInterval()
    return finiteNumber(config("poll_interval_ms", 250)) or 250
end

-- Stream and poll failures can repeat every tick. Log one distinct message,
-- not one per frame, so a broken daemon cannot flood Noctalia's log.
local function logOnce(key, message)
    if state.logged[key] == message then
        return
    end
    state.logged[key] = message
    noctalia.log(message)
end

local function targetOutput()
    local configured = tostring(config("target_output", ""))
    if configured ~= "" then
        return configured
    end
    return barWidget.outputName() or noctalia.focusedOutputName() or ""
end

local function findOutputIn(snapshot, name)
    if snapshot == nil or snapshot.outputs == nil then
        return nil
    end
    for _, output in ipairs(snapshot.outputs) do
        if output.name == name then
            return output
        end
    end
    return nil
end

local function findOutput(name)
    return findOutputIn(state.snapshot, name)
end

local function activeWorkspaceIn(output)
    if output == nil then
        return nil
    end
    for _, workspace in ipairs(output.workspaces or {}) do
        if workspace.active then
            return workspace
        end
    end
    return nil
end

local function activeWorkspaceIdOn(snapshot, outputName)
    local workspace = activeWorkspaceIn(findOutputIn(snapshot, outputName))
    return workspace and workspace.id or nil
end

-- Mirrors step_index() in the daemon, which both cycle policies use.
local function stepIndex(current, delta, count, wrap)
    if count == 0 then
        return 0
    end
    if wrap then
        return ((current + delta) % count + count) % count
    end
    local nextIndex = current + delta
    if nextIndex < 0 then
        return 0
    end
    if nextIndex > count - 1 then
        return count - 1
    end
    return nextIndex
end

local function findWorkspaceIn(snapshot, workspaceId)
    if snapshot == nil or snapshot.outputs == nil then
        return nil, nil
    end
    for _, output in ipairs(snapshot.outputs) do
        for _, workspace in ipairs(output.workspaces or {}) do
            if workspace.id == workspaceId then
                return output, workspace
            end
        end
    end
    return nil, nil
end

local function findWorkspace(workspaceId)
    return findWorkspaceIn(state.snapshot, workspaceId)
end

local function findWindowIn(snapshot, windowId)
    if snapshot == nil or snapshot.outputs == nil then
        return nil, nil, nil, nil
    end
    for _, output in ipairs(snapshot.outputs) do
        for _, workspace in ipairs(output.workspaces or {}) do
            for index, window in ipairs(workspace.windows or {}) do
                if window.id == windowId then
                    return output, workspace, index, window
                end
            end
        end
    end
    return nil, nil, nil, nil
end

local function findWindow(windowId)
    return findWindowIn(state.snapshot, windowId)
end

local function trim(value)
    return string.match(tostring(value or ""), "^%s*(.-)%s*$") or ""
end

local function runAction(arguments, callback)
    local invocation = command(arguments)
    if callback == nil then
        return noctalia.runAsync(invocation)
    end
    return noctalia.runAsync(invocation, callback)
end

local function resultText(result, preferStderr)
    if result == nil then
        return ""
    end
    local primary = trim(preferStderr and result.stderr or result.stdout)
    if primary ~= "" then
        return primary
    end
    return trim(preferStderr and result.stdout or result.stderr)
end

local function actionFailed(result)
    if result == nil or result.exitCode ~= 0 then
        return true
    end
    return string.match(resultText(result, false), "^error:") ~= nil
        or string.match(resultText(result, true), "^error:") ~= nil
end

nextIntentToken = function()
    state.intentSeq = state.intentSeq + 1
    return state.intentSeq
end

-- Record what the authoritative snapshot must show before an action is
-- considered settled. These intents never render: Niri state stays canonical
-- and the next snapshot wins, while the intent only bounds the transitional
-- period and lets a contradictory snapshot clear it early.
beginFocusIntent = function(kind, id)
    if state.snapshot == nil then
        return nil
    end
    local now = noctalia.nowMs()
    local baselineWindowId = nil
    local baselineWorkspaceId = nil
    local outputName = nil
    if kind == "window" then
        local _, _, _, window = findWindowIn(state.snapshot, id)
        if window == nil or state.snapshot.focused_window == id then
            return nil
        end
        baselineWindowId = state.snapshot.focused_window
    else
        local output, workspace = findWorkspaceIn(state.snapshot, id)
        if workspace == nil or workspace.active then
            return nil
        end
        outputName = output and output.name or nil
        baselineWorkspaceId = activeWorkspaceIdOn(state.snapshot, outputName)
    end
    local token = nextIntentToken()
    state.pendingFocus = {
        token = token,
        kind = kind,
        windowId = kind == "window" and id or nil,
        workspaceId = kind == "workspace" and id or nil,
        output = outputName,
        baselineWindowId = baselineWindowId,
        baselineWorkspaceId = baselineWorkspaceId,
        submittedAt = now,
        deadline = now + FOCUS_INTENT_TIMEOUT_MS,
    }
    wakeTicks()
    return token
end

local function captureWorkspaceBaseline()
    local outputName = targetOutput()
    local output = findOutputIn(state.snapshot, outputName)
    if output == nil then
        return nil
    end
    local ids = {}
    local current = nil
    for index, workspace in ipairs(output.workspaces or {}) do
        ids[index] = workspace.id
        if workspace.active then
            current = index
        end
    end
    if #ids == 0 then
        return nil
    end
    current = current or 1
    return {
        kind = "workspace",
        output = outputName,
        ids = ids,
        current = current,
        baselineId = ids[current],
    }
end

local function captureWindowBaseline()
    local outputName = targetOutput()
    local output = findOutputIn(state.snapshot, outputName)
    local workspace = activeWorkspaceIn(output)
    if workspace == nil then
        return nil
    end
    local ids = {}
    local current = nil
    for index, window in ipairs(workspace.windows or {}) do
        ids[index] = window.id
        if state.snapshot.focused_window == window.id then
            current = index
        end
    end
    if current == nil then
        for index, window in ipairs(workspace.windows or {}) do
            if workspace.active_window == window.id then
                current = index
            end
        end
    end
    if #ids == 0 then
        return nil
    end
    current = current or 1
    return {
        kind = "window",
        output = outputName,
        ids = ids,
        current = current,
        baselineId = ids[current],
    }
end

-- The daemon honours bar.scroll_wrap, which the plugin cannot read. Keep both
-- the wrapping and clamping result as acceptable outcomes.
local function cycleExpectation(baseline, totalDelta)
    local count = #baseline.ids
    if count == 0 then
        return nil
    end
    local wrapIndex = stepIndex(baseline.current - 1, totalDelta, count, true) + 1
    local clampIndex = stepIndex(baseline.current - 1, totalDelta, count, false) + 1
    local expected = {}
    if wrapIndex ~= baseline.current then
        expected[baseline.ids[wrapIndex]] = true
    end
    if clampIndex ~= baseline.current then
        expected[baseline.ids[clampIndex]] = true
    end
    if next(expected) == nil then
        return nil
    end
    return expected
end

beginCycleIntent = function(kind, delta)
    if state.snapshot == nil or delta == 0 then
        return nil
    end
    local now = noctalia.nowMs()
    local intent = state.pendingCycle[kind]
    if intent ~= nil and now < intent.deadline then
        -- A queued wheel burst keeps extending the target it already sent.
        intent.totalDelta = intent.totalDelta + delta
        intent.expected = cycleExpectation(intent.baseline, intent.totalDelta)
        intent.token = nextIntentToken()
        intent.deadline = math.min(intent.submittedAt + CYCLE_INTENT_MAX_MS, now + CYCLE_INTENT_TIMEOUT_MS)
        if intent.expected == nil then
            state.pendingCycle[kind] = nil
            return nil
        end
        return intent.token
    end
    local baseline = kind == "workspace" and captureWorkspaceBaseline() or captureWindowBaseline()
    if baseline == nil then
        return nil
    end
    local expected = cycleExpectation(baseline, delta)
    if expected == nil then
        return nil
    end
    intent = {
        token = nextIntentToken(),
        kind = kind,
        baseline = baseline,
        totalDelta = delta,
        expected = expected,
        submittedAt = now,
        deadline = now + CYCLE_INTENT_TIMEOUT_MS,
    }
    state.pendingCycle[kind] = intent
    return intent.token
end

local function clearFocusIntent(token)
    local intent = state.pendingFocus
    if intent ~= nil and intent.token == token then
        state.pendingFocus = nil
    end
end

local function reportActionFailure(label, detail, token)
    logOnce("action:" .. label, "niri-xmb " .. label .. " failed: " .. detail)
    if token ~= nil then
        clearFocusIntent(token)
        poll(true)
    end
end

local function focusWindow(windowId)
    local validatedId = positiveId(windowId)
    if validatedId == nil then
        noctalia.log("niri-xmb: rejected invalid window ID")
        return
    end
    local token = beginFocusIntent("window", validatedId)
    local started = runAction({ "focus-window", "--window-id", idString(validatedId) }, function(result)
        if actionFailed(result) then
            reportActionFailure("window focus", resultText(result, false), token)
        end
    end)
    if not started then
        reportActionFailure("window focus", "runAsync rejected the command", token)
    end
end

local function focusWorkspace(workspaceId)
    local validatedId = positiveId(workspaceId)
    if validatedId == nil then
        noctalia.log("niri-xmb: rejected invalid workspace ID")
        return
    end
    local token = beginFocusIntent("workspace", validatedId)
    local started = runAction({ "focus-workspace", "--workspace-id", idString(validatedId) }, function(result)
        if actionFailed(result) then
            reportActionFailure("workspace focus", resultText(result, false), token)
        end
    end)
    if not started then
        reportActionFailure("workspace focus", "runAsync rejected the command", token)
    end
end

local function addIconCandidate(candidates, seen, value)
    local candidate = trim(value)
    if candidate == "" then
        return
    end

    if not seen[candidate] then
        seen[candidate] = true
        table.insert(candidates, candidate)
    end

    local desktopStem = string.match(candidate, "([^/]+)%.desktop$")
    if desktopStem ~= nil and not seen[desktopStem] then
        seen[desktopStem] = true
        table.insert(candidates, desktopStem)
    end
end

local function iconCandidates(window)
    local candidates = {}
    local seen = {}

    -- Accept common field names so richer snapshots can provide desktop
    -- metadata without another plugin rewrite.
    addIconCandidate(candidates, seen, window.icon_name)
    addIconCandidate(candidates, seen, window.iconName)
    addIconCandidate(candidates, seen, window.desktop_entry)
    addIconCandidate(candidates, seen, window.desktopEntry)
    addIconCandidate(candidates, seen, window.desktop_id)
    addIconCandidate(candidates, seen, window.desktopId)
    addIconCandidate(candidates, seen, window.desktop_file)
    addIconCandidate(candidates, seen, window.desktopFile)

    local appId = trim(window.app_id or window.appId)
    addIconCandidate(candidates, seen, appId)

    local lowerAppId = string.lower(appId)
    for _, suffix in ipairs({ "-terminal", "_terminal", ".terminal", "-window", "_window" }) do
        if string.sub(lowerAppId, -#suffix) == suffix then
            addIconCandidate(candidates, seen, string.sub(appId, 1, #appId - #suffix))
        end
    end

    local tail = string.match(appId, "([^./]+)$")
    if tail ~= appId then
        addIconCandidate(candidates, seen, tail)
    end

    -- Use a title only when it is a stable icon-like token. Dynamic browser
    -- and terminal titles must not create an unbounded negative cache.
    local title = trim(window.title)
    if #title <= 64 and string.match(title, "^[%w._+%-]+$") ~= nil then
        addIconCandidate(candidates, seen, title)
    end
    return candidates
end

local function resolveIconCandidate(candidate, size)
    local key = candidate .. ":" .. tostring(size)
    local cached = state.icons[key]
    if cached ~= nil then
        return cached
    end

    local now = noctalia.nowMs()
    local retryAt = state.iconRetryAt[key]
    if retryAt ~= nil and now < retryAt then
        return nil
    end

    if not state.iconQueued[key] then
        state.iconQueued[key] = true
        table.insert(state.iconQueue, {
            candidate = candidate,
            size = size,
            key = key,
        })
        wakeTicks()
    end
    return nil
end

local function resolveNextQueuedIcon()
    while state.iconQueueHead <= #state.iconQueue do
        local request = state.iconQueue[state.iconQueueHead]
        state.iconQueueHead = state.iconQueueHead + 1
        state.iconQueued[request.key] = nil

        local now = noctalia.nowMs()
        local retryAt = state.iconRetryAt[request.key]
        if state.icons[request.key] == nil and (retryAt == nil or now >= retryAt) then
            -- Resolve a larger source than the logical display size. Noctalia
            -- then downsamples instead of enlarging a low-resolution icon.
            local decodeSize = math.max(64, request.size * 2)
            local resolved = noctalia.appIconPath(request.candidate, decodeSize)
            if resolved ~= nil then
                state.icons[request.key] = resolved
                state.iconRetryAt[request.key] = nil
                state.iconRenderPending = true
            else
                -- Desktop entries can finish loading after the first frame.
                state.iconRetryAt[request.key] = now + 5000
            end
            return
        end
    end

    state.iconQueue = {}
    state.iconQueueHead = 1
end

local function iconPath(window, size)
    for _, candidate in ipairs(iconCandidates(window)) do
        local resolved = resolveIconCandidate(candidate, size)
        if resolved ~= nil then
            return resolved
        end
    end
    return nil
end

local function parseTarget(value)
    local workspaceId, targetWindowId, fraction =
        string.match(tostring(value or ""), "^([^|]+)|([^|]+)|([^|]+)$")
    return positiveId(workspaceId), optionalId(targetWindowId), finiteNumber(fraction)
end

local function shallowCopy(source)
    if type(source) ~= "table" then
        return source
    end
    local copy = {}
    for key, value in pairs(source) do
        copy[key] = value
    end
    return copy
end

local function cloneSnapshotForPreview(snapshot)
    if snapshot == nil then
        return nil
    end
    local copy = shallowCopy(snapshot)
    if type(snapshot.outputs) == "table" then
        local outputs = {}
        for outputIndex, output in ipairs(snapshot.outputs) do
            local outputCopy = shallowCopy(output)
            if type(output.workspaces) == "table" then
                local workspaces = {}
                for wsIndex, workspace in ipairs(output.workspaces) do
                    local wsCopy = shallowCopy(workspace)
                    local windows = {}
                    for winIndex, window in ipairs(workspace.windows or {}) do
                        windows[winIndex] = shallowCopy(window)
                    end
                    wsCopy.windows = windows
                    workspaces[wsIndex] = wsCopy
                end
                outputCopy.workspaces = workspaces
            end
            outputs[outputIndex] = outputCopy
        end
        copy.outputs = outputs
    end
    return copy
end

local function tiledPositionsIn(workspace)
    local ranks = {}
    local tiledIndex = {}
    local lastColumn = nil
    local rank = 0
    local count = 0
    for _, window in ipairs(workspace.windows or {}) do
        if window.floating ~= true then
            count = count + 1
            tiledIndex[window.id] = count
            local column = nonNegativeInteger(window.column)
            if column ~= nil then
                if column ~= lastColumn then
                    rank = rank + 1
                    lastColumn = column
                end
                ranks[window.id] = rank
            end
        end
    end
    return ranks, tiledIndex, count
end

local function applyOptimisticDrop(sourceWindowId, workspaceId, targetWindowId, fraction, dropToken, sourceOnly)
    local _, currentSourceWorkspace, currentSourceIndex, currentSourceWindow = findWindow(sourceWindowId)
    local _, currentTargetWorkspace = findWorkspace(workspaceId)
    if currentSourceWorkspace == nil or currentSourceIndex == nil
        or currentSourceWindow == nil or currentTargetWorkspace == nil then
        return false
    end
    if targetWindowId == sourceWindowId then
        return false
    end
    if currentSourceWindow.floating == true then
        return false
    end
    local currentTargetWindow = nil
    if targetWindowId ~= nil and targetWindowId > 0 then
        local _, _, _, targetWindow = findWindow(targetWindowId)
        if targetWindow ~= nil and targetWindow.floating == true then
            return false
        end
        currentTargetWindow = targetWindow
    end

    local preview = cloneSnapshotForPreview(state.snapshot)
    local _, sourceWorkspace, sourceIndex, sourceWindow = findWindowIn(preview, sourceWindowId)
    local _, targetWorkspace = findWorkspaceIn(preview, workspaceId)
    if sourceWorkspace == nil or sourceIndex == nil or sourceWindow == nil or targetWorkspace == nil then
        return false
    end

    table.remove(sourceWorkspace.windows, sourceIndex)

    targetWorkspace.windows = targetWorkspace.windows or {}
    local insertIndex = #targetWorkspace.windows + 1
    if targetWindowId ~= nil and targetWindowId > 0 then
        for index, window in ipairs(targetWorkspace.windows) do
            if window.id == targetWindowId then
                insertIndex = index
                if fraction >= 0.5 then
                    insertIndex = insertIndex + 1
                end
                break
            end
        end
    end

    sourceWindow.workspace_id = workspaceId
    sourceWindow.floating = false
    table.insert(targetWorkspace.windows, insertIndex, sourceWindow)

    local now = noctalia.nowMs()
    local sameWorkspace = currentSourceWorkspace.id == workspaceId
    local sourceColumn = nonNegativeInteger(currentSourceWindow.column)
    local targetColumn = currentTargetWindow ~= nil and nonNegativeInteger(currentTargetWindow.column) or nil
    local sourceInitialSameColumn = sameWorkspace
        and sourceColumn ~= nil
        and targetColumn ~= nil
        and sourceColumn == targetColumn

    state.snapshot = preview
    -- The optimistic order is a preview, not the truth. It holds only until
    -- the daemon answers for this drop or this deadline passes; whichever
    -- comes first restores canonical state.
    state.pendingDrop = {
        token = dropToken or nextIntentToken(),
        sourceWindowId = sourceWindowId,
        workspaceId = workspaceId,
        targetWindowId = targetWindowId,
        fraction = fraction,
        sameWorkspace = sameWorkspace,
        sourceInitialSameColumn = sourceInitialSameColumn,
        sourceOnly = sourceOnly == true,
        baselineGeneration = state.canonicalSnapshot ~= nil and state.canonicalSnapshot.generation or nil,
        submittedAt = now,
        deadline = now + (sourceOnly and SOURCE_DROP_GRACE_MS or DROP_INTENT_TIMEOUT_MS),
    }
    -- Drop any queued pre-drop frame while retaining state.lastFrame's stream
    -- watermark so stale mirror reads cannot roll back authoritative state.
    state.pendingFrame = nil
    wakeTicks()
    render()
    return true
end

local function pendingDropMatches(snapshot, pending)
    local _, workspace, sourceIndex, sourceWindow = findWindowIn(snapshot, pending.sourceWindowId)
    if workspace == nil or sourceIndex == nil or sourceWindow == nil or workspace.id ~= pending.workspaceId then
        return false
    end
    if sourceWindow.floating == true then
        return false
    end
    local ranks, tiledIndex, tiledCount = tiledPositionsIn(workspace)
    if pending.targetWindowId == nil or pending.targetWindowId <= 0 then
        if not pending.sameWorkspace then
            return true
        end
        return tiledCount > 0 and tiledIndex[sourceWindow.id] == tiledCount
    end
    local _, targetWorkspace, targetIndex, targetWindow = findWindowIn(snapshot, pending.targetWindowId)
    if targetWorkspace == nil or targetIndex == nil or targetWindow == nil or targetWorkspace.id ~= pending.workspaceId then
        return false
    end
    local joinEligible = pending.fraction >= (1 / 3) and pending.fraction <= (2 / 3)
    local sourceRank = ranks[sourceWindow.id]
    local targetRank = ranks[targetWindow.id]
    if sourceRank ~= nil and targetRank ~= nil then
        if joinEligible and not pending.sourceInitialSameColumn and sourceRank == targetRank then
            return true
        end
        if pending.fraction < 0.5 then
            return sourceRank + 1 == targetRank
        end
        return sourceRank == targetRank + 1
    end
    local sourcePos = tiledIndex[sourceWindow.id] or sourceIndex
    local targetPos = tiledIndex[targetWindow.id] or targetIndex
    if pending.fraction < 0.5 then
        return sourcePos + 1 == targetPos
    end
    return sourcePos == targetPos + 1
end

local function onDrop(payload, value, sceneX, sceneY)
    local sourceWindowId = positiveId(payload)
    local workspaceId, targetWindowId, fraction = parseTarget(value)
    if sourceWindowId == nil or workspaceId == nil or targetWindowId == nil
        or fraction == nil or fraction < 0 or fraction > 1 then
        noctalia.log("niri-xmb: rejected malformed drop payload")
        return
    end

    if targetWindowId == sourceWindowId then
        -- Released over the dragged window's own slot: the gesture is a
        -- cancel. The daemon would reject it, which showed an error glyph.
        return
    end

    if targetWindowId > 0 then
        local _, _, _, targetWindow = findWindow(targetWindowId)
        if targetWindow ~= nil and targetWindow.floating == true then
            noctalia.log("niri-xmb: rejected floating window drop target")
            return
        end
    end

    local token = nextIntentToken()
    state.activeDropToken = token
    applyOptimisticDrop(sourceWindowId, workspaceId, targetWindowId, fraction, token, false)

    local arguments = {
        "drop",
        "--source-window-id", idString(sourceWindowId),
        "--target-workspace-id", idString(workspaceId),
        "--fraction", tostring(fraction),
    }
    if targetWindowId > 0 then
        table.insert(arguments, "--target-window-id")
        table.insert(arguments, idString(targetWindowId))
    end

    if config("preserve_cursor_after_drag", true) then
        local host = findOutput(barWidget.outputName() or "")
        local localX = finiteNumber(sceneX)
        local localY = finiteNumber(sceneY)
        if host ~= nil and localX ~= nil and localY ~= nil then
            local hostX = finiteNumber(host.x) or 0
            local hostY = finiteNumber(host.y) or 0
            local cursorX = finiteNumber(hostX + localX)
            local cursorY = finiteNumber(hostY + localY)
            if cursorX ~= nil and cursorY ~= nil then
                table.insert(arguments, "--cursor-x")
                table.insert(arguments, tostring(cursorX))
                table.insert(arguments, "--cursor-y")
                table.insert(arguments, tostring(cursorY))
            end
        end
    end

    local function finishDrop(dropToken, result)
        wakeTicks()
        local pending = state.pendingDrop
        local ownsPending = pending ~= nil and pending.token == dropToken
        if state.activeDropToken ~= nil and dropToken ~= state.activeDropToken then
            -- A newer drag owns drop reconciliation now. Clear only an older
            -- preview belonging to this stale reply without disturbing the
            -- newer drag's state or error indicator.
            if ownsPending then
                state.pendingDrop = nil
                if state.canonicalSnapshot ~= nil then
                    state.snapshot = state.canonicalSnapshot
                    state.renderPending = true
                end
            end
            return
        end
        local response = resultText(result, false)
        -- The daemon answers only after the move is confirmed, the action
        -- fails, or confirmation times out. Either way this reply ends the
        -- optimistic preview and pulls canonical state immediately.
        local pendingAge = nil
        if pending ~= nil and finiteNumber(pending.submittedAt) ~= nil then
            pendingAge = math.max(0, math.floor(noctalia.nowMs() - pending.submittedAt))
        end
        local clearedPreview = false
        if pending ~= nil and (ownsPending or pending.sourceOnly or pending.token <= dropToken) then
            state.pendingDrop = nil
            if state.canonicalSnapshot ~= nil then
                state.snapshot = state.canonicalSnapshot
            end
            clearedPreview = true
        end
        if actionFailed(result) then
            -- One line carries every field needed to reproduce the
            -- rejection against daemon logs: ids and numbers only.
            noctalia.log(string.format(
                "niri-xmb drop failed: source=%s workspace=%s target=%s fraction=%s generation=%s pendingAgeMs=%s response=%s",
                idString(sourceWindowId),
                idString(workspaceId),
                idString(targetWindowId),
                tostring(fraction),
                idString(state.snapshot ~= nil and state.snapshot.generation or nil),
                pendingAge ~= nil and tostring(pendingAge) or "unknown",
                response ~= "" and response or "(empty)"
            ))
            state.dropErrorUntil = noctalia.nowMs() + 2500
            render()
        elseif clearedPreview then
            state.renderPending = true
        end
        poll(true)
    end

    if not runAction(arguments, function(result)
        finishDrop(token, result)
    end) then
        finishDrop(token, nil)
    end
end

local function onSourceDrop(payload, value, _, _)
    local sourceWindowId = positiveId(payload)
    local workspaceId, targetWindowId, fraction = parseTarget(value)
    if sourceWindowId == nil or workspaceId == nil or targetWindowId == nil
        or fraction == nil or fraction < 0 or fraction > 1 then
        return
    end
    local target = findWorkspace(workspaceId)
    if target == nil or target.name == targetOutput() then
        return
    end
    applyOptimisticDrop(sourceWindowId, workspaceId, targetWindowId, fraction, nextIntentToken(), true)
end

local function marker(workspaceId, targetWindowId, fraction, key, height, slop)
    return ui.dropZone({
        key = key,
        -- Keep a thin full-height insertion marker in the idle layout, then
        -- let the host animate it to the dragged icon's width while it is
        -- targeted, so neighbouring icons slide aside as a drop preview.
        -- The marker's hit slop makes the insertion point reachable without
        -- idle gaps.
        width = 4,
        height = height,
        accepts = { "niri-window" },
        value = idString(workspaceId) .. "|" .. idString(targetWindowId) .. "|" .. tostring(fraction),
        onDrop = onDrop,
        hitSlop = slop,
        expandOnDrag = true,
        fill = "#00000000",
    })
end

local function windowVisual(window, iconSize, indicatorMode)
    local path = iconPath(window, iconSize)
    local children = {}
    if path ~= nil then
        table.insert(children, ui.image({
            key = "image",
            path = path,
            width = iconSize,
            height = iconSize,
            fit = "contain",
            radius = 4,
        }))
    else
        table.insert(children, ui.glyph({
            key = "fallback",
            name = "apps",
            size = iconSize,
            color = window.urgent and "error" or "on_surface",
        }))
    end

    if window.focused and indicatorMode ~= "none" then
        local indicator
        local indicatorSize
        if indicatorMode == "underline" then
            indicatorSize = 2
            indicator = ui.box({
                key = "active-underline",
                width = math.max(8, math.floor(iconSize * 0.62 + 0.5)),
                height = indicatorSize,
                radius = indicatorSize / 2,
                fill = "primary",
            })
        else
            indicatorSize = math.max(4, math.floor(iconSize * 0.32 + 0.5))
            indicator = ui.box({
                key = "active-dot",
                width = indicatorSize,
                height = indicatorSize,
                radius = indicatorSize / 2,
                fill = "primary",
            })
        end
        return {
            ui.column({
                key = "focused-content-" .. indicatorMode,
                width = iconSize,
                height = iconSize,
                align = "center",
                justify = "center",
                gap = -indicatorSize,
            }, {
                children[1],
                indicator,
            }),
        }
    end

    return children
end

local function windowItem(window, iconSize, allowDrag, indicatorMode)
    local windowId = window.id
    local hovered = state.hoveredWindowId == windowId
    local props = {
        key = "window-" .. idString(windowId),
        width = iconSize + 6,
        height = iconSize + 6,
        align = "center",
        justify = "center",
        padding = 3,
        radius = (iconSize + 6) / 2,
        fill = hovered and "on_surface/0.10" or "#00000000",
        border = window.urgent and "error/0.90" or "#00000000",
        borderWidth = window.urgent and 1 or 0,
        opacity = window.floating and 0.78 or 1.0,
        tooltip = tostring(window.title or window.app_id or ""),
        onClick = function()
            focusWindow(windowId)
        end,
        onHover = function(value)
            if tostring(value) == "true" then
                if state.hoveredWindowId ~= windowId then
                    state.hoveredWindowId = windowId
                    render()
                end
            elseif state.hoveredWindowId == windowId then
                state.hoveredWindowId = nil
                render()
            end
        end,
    }

    local children = windowVisual(window, iconSize, indicatorMode)
    if allowDrag then
        props.dragType = "niri-window"
        props.payload = idString(windowId)
        props.onDragEnd = onSourceDrop
        props.previewAncestor = 0
        -- Keep the dimmed source in its slot while the ghost follows the
        -- pointer. Lifting it out of layout removes its width in one frame
        -- while the target marker takes 200 ms to grow back, so the strip
        -- snaps left at drag start, a lone window's pill collapses, and the
        -- pointer lands on a different pill than it started on.
        props.liftFromLayout = false
        return ui.dragSource(props, children)
    end
    return ui.row(props, children)
end

local function workspaceNode(workspace, iconSize, allowDrag, allowJoin, indicatorMode, inactiveOpacity)
    local windows = workspace.windows or {}
    local itemHeight = iconSize + 6
    -- Marker positions are one item plus one marker apart. Use a small overlap
    -- so every point on an icon resolves to its left or right insertion zone.
    local slop = (itemHeight + 1) * 0.5 + 0.5
    -- Join fractions stay inside the daemon's [1/3, 2/3] center band while
    -- preserving left (< 0.5) and right (>= 0.5) edge direction if join is off.
    local leftFraction = allowJoin and 0.4 or 0.25
    local rightFraction = allowJoin and 0.6 or 0.75
    local rowChildren = {}

    local tiledCount = 0
    local lastTiledIndex = nil
    for index, window in ipairs(windows) do
        if window.floating ~= true then
            tiledCount = tiledCount + 1
            lastTiledIndex = index
        end
    end

    for index, window in ipairs(windows) do
        local isTiled = window.floating ~= true
        if allowDrag and isTiled then
            table.insert(rowChildren, marker(
                workspace.id,
                window.id,
                leftFraction,
                "before-" .. idString(window.id),
                itemHeight,
                slop
            ))
        end
        table.insert(rowChildren, windowItem(window, iconSize, allowDrag, indicatorMode))
        if allowDrag and isTiled and index == lastTiledIndex then
            table.insert(rowChildren, marker(
                workspace.id,
                window.id,
                rightFraction,
                "after-" .. idString(window.id),
                itemHeight,
                slop
            ))
        end
    end

    if allowDrag and #windows > 0 and tiledCount == 0 then
        -- All windows in this workspace are floating, which the daemon cannot
        -- target without a canvas position. Keep a workspace-level drop zone
        -- so drags still land on the workspace.
        table.insert(rowChildren, marker(
            workspace.id,
            0,
            0.5,
            "workspace-drop-" .. idString(workspace.id),
            itemHeight,
            slop
        ))
    end

    local urgent = workspace.urgent == true
    for _, window in ipairs(windows) do
        if window.urgent then
            urgent = true
            break
        end
    end

    if #windows == 0 then
        local emptyProps = {
            key = "empty-" .. idString(workspace.id),
            width = itemHeight,
            height = itemHeight,
            align = "center",
            justify = "center",
            radius = itemHeight / 2,
            fill = "#00000000",
            onClick = function()
                focusWorkspace(workspace.id)
            end,
        }
        if allowDrag then
            emptyProps.accepts = { "niri-window" }
            emptyProps.value = idString(workspace.id) .. "|0|0.5"
            emptyProps.onDrop = onDrop
            emptyProps.hitSlop = 0
            emptyProps.expandOnDrag = false
        end

        local emptyChild = ui.box({
            key = "empty-dot",
            width = 8,
            height = 8,
            radius = 4,
            fill = workspace.active and "primary" or "on_surface_variant/0.55",
        })
        local emptyNode = allowDrag and ui.dropZone(emptyProps, { emptyChild })
            or ui.row(emptyProps, { emptyChild })
        table.insert(rowChildren, emptyNode)
    end

    local groupFill = workspace.active and "surface_variant/0.52" or "surface_variant/0.18"
    local groupBorder = workspace.active and "primary/0.65" or "primary/0.16"
    if urgent then
        groupFill = "error/0.18"
        groupBorder = "error/0.80"
    end

    local groupChildren = {
        ui.row({
            key = "windows",
            align = "center",
            gap = 0,
        }, rowChildren),
    }

    local props = {
        -- Re-key the auto-sized state when an empty workspace gains windows.
        -- The host otherwise retains the empty pill's fixed width for one
        -- frame, which makes the tuned insertion animation jump.
        key = (#windows == 0 and "workspace-empty-" or "workspace-auto-") .. idString(workspace.id),
        direction = "row",
        align = "center",
        justify = "center",
        paddingH = 3,
        paddingV = 2,
        radius = (itemHeight + 4) / 2,
        fill = groupFill,
        border = groupBorder,
        borderWidth = 1,
        opacity = urgent and 1.0 or (workspace.active and 1.0 or inactiveOpacity),
    }
    if #windows == 0 then
        props.width = itemHeight + 6
    end

    if allowDrag then
        props.accepts = { "niri-window" }
        props.value = idString(workspace.id) .. "|0|0.5"
        props.onDrop = onDrop
        props.hitSlop = 0
        props.expandOnDrag = false
        return ui.dropZone(props, groupChildren)
    end
    return ui.column(props, groupChildren)
end

render = function()
    local output = findOutput(targetOutput())
    if output == nil then
        if config("hide_when_output_missing", false) then
            state.hoveredWindowId = nil
            barWidget.render(ui.row({
                key = "niri-xmb-missing-hidden",
                visible = false,
            }))
            return
        end
        barWidget.render(ui.row({
            key = "niri-xmb-missing",
            align = "center",
            gap = 4,
            paddingH = 4,
        }, {
            ui.glyph({
                key = "warning",
                name = "alert-circle",
                size = 18,
                color = "error",
            }),
        }))
        return
    end

    local iconSize = math.floor(config("icon_size", 22))
    local allowDrag = config("allow_drag", true)
    local allowJoin = config("allow_column_join", false)
    local indicatorMode = string.lower(tostring(config("active_indicator_mode", "dot")))
    if indicatorMode ~= "dot" and indicatorMode ~= "underline" and indicatorMode ~= "none" then
        indicatorMode = "dot"
    end
    local hideEmpty = config("hide_empty_workspaces", false)
    local inactiveOpacity = config("group_opacity", 0.95)
    local children = {}

    for _, workspace in ipairs(output.workspaces or {}) do
        local windows = workspace.windows or {}
        if not hideEmpty or workspace.active or workspace.focused or workspace.urgent or #windows > 0 then
            table.insert(children, workspaceNode(
                workspace,
                iconSize,
                allowDrag,
                allowJoin,
                indicatorMode,
                inactiveOpacity
            ))
        end
    end

    if state.dropErrorUntil ~= nil then
        if noctalia.nowMs() < state.dropErrorUntil then
            table.insert(children, ui.glyph({
                key = "drop-error",
                name = "alert-circle",
                size = math.max(12, iconSize - 8),
                color = "error",
            }))
        else
            state.dropErrorUntil = nil
        end
    end

    barWidget.render(ui.row({
        key = "niri-xmb-root",
        align = "center",
        gap = 3,
    }, children))
end

-- Frame identity -----------------------------------------------------------

local function tupleAdvances(frame, reference)
    if frame.generation ~= reference.generation then
        return frame.generation > reference.generation
    end
    return frame.contentRevision > reference.contentRevision
end

-- Stream frames from one daemon run are ordered by epoch, generation, and
-- content_revision: an event reconnect increments epoch, while a title-only
-- change keeps epoch and generation and moves the revision. Poll frames have
-- no instance, so while the stream is healthy they can only advance past the
-- current tuple and inherit the stream watermark to fence stale frames.
local function frameIsNewer(frame, reference)
    if reference == nil then
        return true
    end
    if frame.instance ~= nil and reference.instance ~= nil then
        if frame.instance ~= reference.instance then
            return true
        end
        local fe = frame.epoch or 0
        local re = reference.epoch or 0
        if fe ~= re then
            return fe > re
        end
        return tupleAdvances(frame, reference)
    end
    if frame.instance ~= nil then
        return true
    end
    if reference.instance ~= nil then
        if frame.generation == reference.generation
            and frame.contentRevision == reference.contentRevision then
            return false
        end
        if state.streamMode == "healthy" then
            return tupleAdvances(frame, reference)
        end
        if tupleAdvances(frame, reference) then
            return true
        end
        if state.streamLastFrameAt ~= nil and frame.requestedAt ~= nil
            and frame.requestedAt <= state.streamLastFrameAt then
            return false
        end
        return true
    end
    return frame.generation ~= reference.generation
        or frame.contentRevision ~= reference.contentRevision
end

local function queueFrame(frame)
    local reference = state.pendingFrame or state.lastFrame
    if not frameIsNewer(frame, reference) then
        return false
    end
    if frame.instance == nil and reference ~= nil and reference.instance ~= nil
        and tupleAdvances(frame, reference) then
        -- Preserve the live stream watermark when a poll recovers a newer
        -- frame (such as an oversized stream line) from the same daemon run.
        frame.instance = reference.instance
        frame.epoch = reference.epoch
    end
    state.pendingFrame = frame
    wakeTicks()
    return true
end

local function snapshotFromPoll(decoded, receivedAt, requestedAt)
    if type(decoded) ~= "table" then
        return nil, "not an object"
    end
    local generation = nonNegativeInteger(decoded.generation)
    if generation == nil then
        return nil, "missing generation"
    end
    return {
        instance = nil,
        generation = generation,
        contentRevision = nonNegativeInteger(decoded.content_revision) or 0,
        snapshot = decoded,
        source = "poll",
        receivedAt = receivedAt or noctalia.nowMs(),
        requestedAt = requestedAt,
    }
end

-- Native stream transport --------------------------------------------------

local STREAM_END_FRAME = '{"type":"stream_end"}'

local function streamCommand()
    -- runStream has no exit callback in this API level. The trailing printf
    -- runs only if the subscribe client itself exits, which turns an
    -- otherwise silent death into one parsable line.
    return command({ "subscribe" }) .. "; printf '%s\\n' " .. shellQuote(STREAM_END_FRAME)
end

local function streamRetryDelay()
    local exponent = math.max(0, state.streamLaunches - 1)
    local delay = STREAM_RETRY_MIN_MS * (2 ^ exponent)
    if delay > STREAM_RETRY_MAX_MS then
        delay = STREAM_RETRY_MAX_MS
    end
    return delay
end

local function disableStreamPermanently(now)
    -- Incrementing streamGeneration detaches the current runStream callback so
    -- any late connection, hello, error, or stream_end line cannot revive it.
    state.streamGeneration = state.streamGeneration + 1
    state.streamMode = "unavailable"
    state.streamInstance = nil
    state.streamFrameDeadline = nil
    state.streamNextAttemptAt = nil
    state.streamResyncAt = nil
    state.nextPollAt = now
end

local function markStreamHealthy(now)
    local wasHealthy = state.streamMode == "healthy"
    state.streamMode = "healthy"
    state.streamNextAttemptAt = nil
    state.streamFrameDeadline = nil
    state.streamResyncAt = now + STREAM_RESYNC_MS
    state.nextPollAt = nil
    if not wasHealthy and state.mirrorPath == nil then
        state.nextMirrorLearnAt = nil
        learnMirrorPath(now)
    end
end

local function handleStreamLine(line)
    if type(line) ~= "string" then
        return
    end
    local stripped = trim(line)
    if stripped == "" then
        return
    end
    local now = noctalia.nowMs()
    local ok, decoded = pcall(noctalia.json.decode, stripped)
    if not ok or type(decoded) ~= "table" then
        disableStreamPermanently(now)
        logOnce("stream-protocol", "niri-xmb: stream emitted a non-JSON line; using snapshot polling")
        return
    end

    local kind = decoded.type

    if kind == "hello" then
        local protocol = nonNegativeInteger(decoded.protocol)
        local schema = nonNegativeInteger(decoded.schema)
        local instance = decoded.instance
        if protocol ~= STREAM_PROTOCOL or schema ~= STREAM_SCHEMA
            or type(instance) ~= "string" or instance == "" then
            disableStreamPermanently(now)
            logOnce("stream-hello", string.format(
                "niri-xmb: unsupported stream hello (protocol=%s schema=%s); using snapshot polling",
                tostring(decoded.protocol),
                tostring(decoded.schema)
            ))
            return
        end
        if state.pendingFrame ~= nil and state.pendingFrame.instance ~= nil
            and state.pendingFrame.instance ~= instance then
            -- A queued frame from the replaced daemon must not be applied
            -- after the new instance's hello.
            state.pendingFrame = nil
        end
        state.streamInstance = instance
        state.streamMode = "awaiting"
        state.streamFrameDeadline = now + STREAM_SNAPSHOT_TIMEOUT_MS
        return
    end

    if kind == "snapshot" then
        local protocol = nonNegativeInteger(decoded.protocol)
        local schema = nonNegativeInteger(decoded.schema)
        local instance = decoded.instance
        local generation = nonNegativeInteger(decoded.generation)
        local body = decoded.snapshot
        if protocol ~= STREAM_PROTOCOL or schema ~= STREAM_SCHEMA
            or type(instance) ~= "string" or instance == ""
            or generation == nil or type(body) ~= "table" then
            logOnce("stream-frame", "niri-xmb: rejected malformed stream snapshot frame")
            return
        end
        if state.streamInstance ~= nil and instance ~= state.streamInstance then
            -- A replaced daemon's buffered frame must not overwrite the new
            -- instance's state.
            return
        end
        if nonNegativeInteger(body.generation) ~= generation then
            logOnce("stream-generation", "niri-xmb: rejected stream frame with a mismatched snapshot generation")
            return
        end
        local epoch = nonNegativeInteger(decoded.epoch) or 0
        state.streamInstance = instance
        state.streamLastFrameAt = now
        state.streamFrameSeq = state.streamFrameSeq + 1
        markStreamHealthy(now)
        queueFrame({
            instance = instance,
            epoch = epoch,
            generation = generation,
            contentRevision = nonNegativeInteger(body.content_revision) or 0,
            snapshot = body,
            source = "stream",
            receivedAt = now,
        })
        return
    end

    if kind == "connection" then
        state.streamMode = "reconnecting"
        state.streamFrameDeadline = nil
        state.nextPollAt = now
        logOnce(
            "stream-connection",
            "niri-xmb: state stream disconnected (" .. tostring(decoded.reason or "daemon socket closed")
                .. "); polling fallback active"
        )
        return
    end

    if kind == "error" then
        local code = tostring(decoded.code or "unknown")
        local message = tostring(decoded.message or "")
        if decoded.retryable == true then
            -- The subscribe client owns reconnecting for this connection.
            state.streamMode = "reconnecting"
            state.streamFrameDeadline = nil
            state.nextPollAt = now
            logOnce("stream-error:" .. code, "niri-xmb: stream busy (" .. code .. "); polling fallback active")
        else
            disableStreamPermanently(now)
            logOnce(
                "stream-error:" .. code,
                "niri-xmb: stream unavailable (" .. code .. ": " .. message .. "); polling fallback active"
            )
        end
        return
    end

    if kind == "stream_end" then
        state.streamGeneration = state.streamGeneration + 1
        state.streamInstance = nil
        state.streamMode = "retrying"
        state.streamFrameDeadline = nil
        state.streamResyncAt = nil
        state.nextPollAt = now
        state.streamNextAttemptAt = now + streamRetryDelay()
        logOnce("stream-end", "niri-xmb: state stream process ended; polling fallback active")
        return
    end
    -- Unknown frame types are ignored so a newer daemon can add fields.
end

local function startStream()
    if type(noctalia.runStream) ~= "function" then
        state.streamMode = "unavailable"
        logOnce("stream-api", "niri-xmb: Noctalia has no runStream; using snapshot polling")
        return false
    end
    if state.streamLaunches >= STREAM_MAX_LAUNCHES then
        state.streamMode = "unavailable"
        logOnce("stream-launch-limit", "niri-xmb: stream launch limit reached; using snapshot polling")
        return false
    end
    if state.streamMode == "healthy" or state.streamMode == "connecting" or state.streamMode == "awaiting" then
        return false
    end

    local now = noctalia.nowMs()
    state.streamLaunches = state.streamLaunches + 1
    state.streamGeneration = state.streamGeneration + 1
    local generation = state.streamGeneration
    state.streamBackend = backend()
    state.streamInstance = nil
    state.streamMode = "connecting"
    state.streamNextAttemptAt = nil
    state.streamFrameDeadline = now + STREAM_START_TIMEOUT_MS
    state.nextPollAt = now

    local started = noctalia.runStream(streamCommand(), function(line)
        if state.streamGeneration ~= generation then
            return
        end
        local ok, err = pcall(handleStreamLine, line)
        if not ok then
            logOnce("stream-callback", "niri-xmb: stream callback failed: " .. tostring(err))
        end
        -- A lost stream must start polling now, not on the next idle tick.
        applyTickInterval()
    end)

    if started then
        logOnce("stream-start", "niri-xmb: subscribed to the daemon state stream")
        return true
    end
    state.streamMode = "retrying"
    state.streamNextAttemptAt = now + streamRetryDelay()
    logOnce("stream-start-failed", "niri-xmb: runStream rejected the subscription; using snapshot polling")
    return false
end

-- Pending input intents ----------------------------------------------------

local function resolveFocusIntent(snapshot, now)
    local intent = state.pendingFocus
    if intent == nil then
        return
    end
    if intent.kind == "window" then
        if snapshot.focused_window == intent.windowId then
            state.pendingFocus = nil
            return
        end
        local _, _, _, window = findWindowIn(snapshot, intent.windowId)
        if window == nil then
            state.pendingFocus = nil
            return
        end
        if snapshot.focused_window ~= nil and snapshot.focused_window ~= intent.baselineWindowId then
            state.pendingFocus = nil
            return
        end
    else
        local _, workspace = findWorkspaceIn(snapshot, intent.workspaceId)
        if workspace == nil then
            state.pendingFocus = nil
            return
        end
        if workspace.active then
            state.pendingFocus = nil
            return
        end
        local active = activeWorkspaceIdOn(snapshot, intent.output)
        if active ~= nil and active ~= intent.baselineWorkspaceId then
            state.pendingFocus = nil
            return
        end
    end
    if now >= intent.deadline then
        state.pendingFocus = nil
        logOnce("focus-timeout", "niri-xmb: focus was not confirmed; refreshing state")
        poll(true)
    end
end

local function resolveCycleIntent(kind, snapshot, now)
    local intent = state.pendingCycle[kind]
    if intent == nil then
        return
    end
    local actual
    if intent.baseline.kind == "workspace" then
        actual = activeWorkspaceIdOn(snapshot, intent.baseline.output)
    else
        actual = snapshot.focused_window
    end
    if actual ~= nil and intent.expected[actual] then
        state.pendingCycle[kind] = nil
        return
    end
    if actual ~= nil and actual ~= intent.baseline.baselineId then
        -- Authoritative state moved somewhere the queued target did not
        -- predict, so waiting for the prediction would only delay the truth.
        state.pendingCycle[kind] = nil
        return
    end
    if now >= intent.deadline then
        state.pendingCycle[kind] = nil
        logOnce("cycle-timeout:" .. kind, "niri-xmb: " .. kind .. " cycle was not confirmed; refreshing state")
        poll(true)
    end
end

local function expireIntents(now)
    local drop = state.pendingDrop
    if drop ~= nil and now >= drop.deadline then
        state.pendingDrop = nil
        if state.canonicalSnapshot ~= nil then
            state.snapshot = state.canonicalSnapshot
        end
        state.renderPending = true
        if not drop.sourceOnly then
            logOnce("drop-timeout", "niri-xmb: drop preview expired before confirmation; refreshing state")
        end
        poll(true)
    end
    local focus = state.pendingFocus
    if focus ~= nil and now >= focus.deadline then
        state.pendingFocus = nil
        logOnce("focus-timeout", "niri-xmb: focus was not confirmed; refreshing state")
        poll(true)
    end
    for _, kind in ipairs({ "workspace", "window" }) do
        local intent = state.pendingCycle[kind]
        if intent ~= nil and now >= intent.deadline then
            state.pendingCycle[kind] = nil
            logOnce("cycle-timeout:" .. kind, "niri-xmb: " .. kind .. " cycle was not confirmed; refreshing state")
            poll(true)
        end
    end
    if state.dropErrorUntil ~= nil and now >= state.dropErrorUntil then
        state.dropErrorUntil = nil
        state.renderPending = true
    end
end

-- Applying state -----------------------------------------------------------

-- Everything that happens once a snapshot has been decoded, whether it came
-- from the stream or from the polling fallback.
local function applySnapshot(frame)
    local decoded = frame.snapshot
    local observedAt = frame.receivedAt or noctalia.nowMs()
    state.canonicalSnapshot = decoded
    resolveFocusIntent(decoded, observedAt)
    resolveCycleIntent("workspace", decoded, observedAt)
    resolveCycleIntent("window", decoded, observedAt)
    if state.dropErrorUntil ~= nil and observedAt >= state.dropErrorUntil then
        state.dropErrorUntil = nil
    end

    local pending = state.pendingDrop
    if pending ~= nil then
        if pendingDropMatches(decoded, pending) then
            state.pendingDrop = nil
        elseif pending.sourceOnly and pending.baselineGeneration ~= nil
            and frame.generation ~= nil and frame.generation ~= pending.baselineGeneration then
            -- Source-side cross-output previews have no action callback; any
            -- newer authoritative generation supersedes them immediately.
            state.pendingDrop = nil
        elseif observedAt >= pending.deadline then
            state.pendingDrop = nil
        else
            return true
        end
    end
    state.snapshot = decoded
    state.renderPending = true
    return true
end

local function applyPendingFrame()
    local frame = state.pendingFrame
    if frame == nil then
        return false
    end
    state.pendingFrame = nil
    if not applySnapshot(frame) then
        return false
    end
    state.lastFrame = {
        instance = frame.instance,
        epoch = frame.epoch,
        generation = frame.generation,
        contentRevision = frame.contentRevision,
    }
    return true
end

-- Polling fallback ---------------------------------------------------------

-- One `status` call teaches the widget where the snapshot mirror lives.
-- After that every tick is a file read: no process, no socket.
learnMirrorPath = function(now)
    if state.mirrorPath ~= nil then
        return
    end
    if state.learningMirror then
        if state.mirrorLearnDeadline ~= nil and now >= state.mirrorLearnDeadline then
            state.learningMirror = false
            state.mirrorLearnDeadline = nil
        else
            return
        end
    end
    if state.nextMirrorLearnAt ~= nil and now < state.nextMirrorLearnAt then
        return
    end
    state.learningMirror = true
    state.mirrorLearnDeadline = now + MIRROR_LEARN_TIMEOUT_MS
    state.mirrorLearnSeq = state.mirrorLearnSeq + 1
    local learnSeq = state.mirrorLearnSeq
    local learnBackendGen = state.backendGeneration
    local started = noctalia.runAsync(command({ "status" }), function(result)
        if learnBackendGen ~= state.backendGeneration or learnSeq ~= state.mirrorLearnSeq then
            return
        end
        state.learningMirror = false
        state.mirrorLearnDeadline = nil
        if result == nil or result.exitCode ~= 0 then
            state.nextMirrorLearnAt = noctalia.nowMs() + 10000
            return
        end
        local ok, decoded = pcall(noctalia.json.decode, result.stdout or "")
        if ok and type(decoded) == "table"
            and type(decoded.snapshot_mirror) == "string"
            and decoded.snapshot_mirror ~= "" then
            state.mirrorPath = decoded.snapshot_mirror
            state.nextMirrorLearnAt = nil
        else
            state.nextMirrorLearnAt = noctalia.nowMs() + 10000
        end
    end)
    if not started and learnBackendGen == state.backendGeneration and learnSeq == state.mirrorLearnSeq then
        state.learningMirror = false
        state.mirrorLearnDeadline = nil
        state.nextMirrorLearnAt = now + 10000
    end
end

poll = function(force)
    local now = noctalia.nowMs()
    if not force and state.streamMode == "healthy" then
        return
    end
    if state.polling then
        if force or (state.pollDeadline ~= nil and now >= state.pollDeadline) then
            state.polling = false
            state.activePollSeq = nil
            state.pollDeadline = nil
        else
            return
        end
    end

    local interval = pollInterval()
    if not force and state.nextPollAt ~= nil and now < state.nextPollAt then
        return
    end
    state.forcePollPending = false
    state.nextPollAt = now + interval
    learnMirrorPath(now)

    local pollBackendGen = state.backendGeneration
    local requestedAt = now
    local startStreamSeq = state.streamFrameSeq
    state.pollSeq = state.pollSeq + 1
    local sequence = state.pollSeq

    local function beginPoll(seq)
        state.polling = true
        state.activePollSeq = seq
        state.pollDeadline = noctalia.nowMs() + math.max(interval * 4, 1000)
    end
    local function endPoll(seq)
        if state.activePollSeq ~= seq then
            return
        end
        state.polling = false
        state.activePollSeq = nil
        state.pollDeadline = nil
        state.nextPollAt = noctalia.nowMs() + interval
    end

    local function handleDecoded(decoded, errorMessage)
        local frame, reason = snapshotFromPoll(decoded, noctalia.nowMs(), requestedAt)
        if frame == nil then
            logOnce("poll-json", "niri-xmb snapshot JSON failed: " .. tostring(errorMessage or reason or "invalid JSON"))
            return
        end
        queueFrame(frame)
    end

    local function acceptPoll()
        if sequence < state.lastPollResultSeq then
            return false
        end
        state.lastPollResultSeq = sequence
        if state.streamMode == "healthy"
            and (state.streamFrameSeq ~= startStreamSeq or requestedAt < (state.streamLastFrameAt or 0)) then
            -- A stream frame arrived while this read was outstanding.
            return false
        end
        return true
    end

    local function decodeJson(raw)
        local ok, decoded, errorMessage = pcall(noctalia.json.decode, raw)
        if not ok then
            return nil, decoded
        end
        return decoded, errorMessage
    end

    local function pollByProcess()
        beginPoll(sequence)
        local started = noctalia.runAsync(command({ "snapshot" }), function(result)
            if pollBackendGen ~= state.backendGeneration then
                return
            end
            local isActive = state.activePollSeq == sequence
            endPoll(sequence)
            if not isActive or not acceptPoll() then
                return
            end
            if result == nil or result.exitCode ~= 0 then
                local detail = resultText(result, true)
                logOnce(
                    "poll-process",
                    "niri-xmb snapshot failed: " .. (detail ~= "" and detail or "snapshot failed")
                )
                return
            end
            local decoded, errorMessage = decodeJson(result.stdout or "")
            handleDecoded(decoded, errorMessage)
        end)
        if not started then
            endPoll(sequence)
            if force then
                state.forcePollPending = true
            end
        end
    end

    if state.mirrorPath ~= nil and type(noctalia.readFileAsync) == "function" then
        beginPoll(sequence)
        local started = noctalia.readFileAsync(state.mirrorPath, function(contents, err)
            if pollBackendGen ~= state.backendGeneration then
                return
            end
            local isActive = state.activePollSeq == sequence
            endPoll(sequence)
            if err ~= nil or contents == nil then
                if isActive then
                    state.mirrorPath = nil
                    state.nextMirrorLearnAt = noctalia.nowMs() + 10000
                    pollByProcess()
                end
                return
            end
            if not isActive or not acceptPoll() then
                return
            end
            local decoded, errorMessage = decodeJson(contents)
            handleDecoded(decoded, errorMessage)
        end)
        if started then
            return
        end
        endPoll(sequence)
    end

    pollByProcess()
end

local function desiredTickInterval()
    if state.scrollFlushAt ~= nil then
        return STREAM_TICK_MS
    end
    local mode = state.streamMode
    if mode == "connecting" or mode == "awaiting" then
        return STREAM_TICK_MS
    end
    if mode ~= "healthy" then
        return pollInterval()
    end
    if noctalia.nowMs() < state.activeUntil or state.iconQueueHead <= #state.iconQueue then
        return STREAM_TICK_MS
    end
    -- Deadlines that only a tick can end: previews, intents, the error glyph,
    -- and a mirror read.
    if state.pendingDrop ~= nil or state.dropErrorUntil ~= nil or state.pendingFocus ~= nil
        or state.pendingCycle.workspace ~= nil or state.pendingCycle.window ~= nil
        or state.forcePollPending or state.polling then
        return pollInterval()
    end
    return STREAM_IDLE_TICK_MS
end

applyTickInterval = function()
    local desired = desiredTickInterval()
    if state.tickIntervalMs == desired then
        return
    end
    state.tickIntervalMs = desired
    noctalia.setUpdateInterval(desired)
end

wakeTicks = function()
    state.activeUntil = noctalia.nowMs() + STREAM_ACTIVE_MS
    applyTickInterval()
end

local function manageStream(now)
    local mode = state.streamMode
    if mode == "connecting" then
        if state.streamFrameDeadline ~= nil and now >= state.streamFrameDeadline then
            state.streamMode = "retrying"
            state.streamFrameDeadline = nil
            state.streamNextAttemptAt = now + streamRetryDelay()
            logOnce("stream-silent", "niri-xmb: stream produced no frames; retrying with backoff")
        end
    elseif mode == "awaiting" then
        if state.streamFrameDeadline ~= nil and now >= state.streamFrameDeadline then
            state.streamMode = "stalled"
            state.streamFrameDeadline = nil
            logOnce("stream-no-snapshot", "niri-xmb: stream connected without a snapshot; polling fallback active")
        end
    elseif mode == "retrying" then
        if state.streamNextAttemptAt == nil or now >= state.streamNextAttemptAt then
            startStream()
        end
    end
end

-- A runStream line above Noctalia's 64 KiB cap is dropped silently, and the
-- stream process has no exit callback. A cheap mirror read recovers both
-- cases without restoring per-tick process polling.
local function maybeResyncStream(now)
    if state.streamMode ~= "healthy" then
        state.streamResyncAt = nil
        return
    end
    if state.streamResyncAt == nil then
        state.streamResyncAt = now + STREAM_RESYNC_MS
        return
    end
    if now < state.streamResyncAt then
        return
    end
    state.streamResyncAt = now + STREAM_RESYNC_MS
    if state.mirrorPath == nil then
        learnMirrorPath(now)
    end
    if state.mirrorPath ~= nil then
        poll(true)
    end
end

local function dispatchCycle(kind, delta)
    local outputName = targetOutput()
    if outputName == "" then
        return
    end
    -- Register the expectation before the process starts, against the state
    -- the daemon will also see. A failure callback invalidates the queued
    -- target even if a newer burst has already moved the token.
    beginCycleIntent(kind, delta)
    local arguments
    if kind == "workspace" then
        arguments = { "cycle-workspace", "--output", outputName, "--delta", idString(delta) }
    else
        arguments = { "cycle-window", "--output", outputName, "--delta", idString(delta) }
    end
    local started = runAction(arguments, function(result)
        if actionFailed(result) then
            state.pendingCycle[kind] = nil
            logOnce(
                "cycle-failure:" .. kind,
                "niri-xmb " .. kind .. " cycle failed: " .. resultText(result, false)
            )
            poll(true)
        end
    end)
    if not started then
        state.pendingCycle[kind] = nil
        logOnce("cycle-dispatch:" .. kind, "niri-xmb " .. kind .. " cycle dispatch was rejected")
        poll(true)
    end
end

local function flushScroll()
    if state.scrollFlushAt == nil or noctalia.nowMs() < state.scrollFlushAt then
        return
    end
    state.scrollFlushAt = nil
    local vertical = state.pendingScroll.vertical
    local horizontal = state.pendingScroll.horizontal
    state.pendingScroll.vertical = 0
    state.pendingScroll.horizontal = 0
    if vertical ~= 0 then
        dispatchCycle("workspace", vertical)
    end
    if horizontal ~= 0 then
        dispatchCycle("window", horizontal)
    end
end

function update()
    local now = noctalia.nowMs()
    flushScroll()
    manageStream(now)
    applyPendingFrame()
    expireIntents(now)
    if state.forcePollPending then
        poll(true)
    else
        poll(false)
    end
    maybeResyncStream(now)
    applyPendingFrame()
    applyTickInterval()

    -- State frames, icon resolution, and presentation expiry share one render
    -- per tick. Pointer and keyboard callbacks still render immediately.
    if state.iconRenderPending then
        state.iconRenderPending = false
        state.renderPending = false
        render()
        return
    end
    if state.renderPending then
        state.renderPending = false
        render()
        return
    end
    resolveNextQueuedIcon()
    if state.iconRenderPending then
        state.iconRenderPending = false
        render()
    end
end

function onScroll(axis, steps, startsGesture)
    -- The host reports complete signed logical steps for a wheel and fractional
    -- deltas for a touchpad. Keep integer bursts intact, but require a
    -- fractional gesture to accumulate a full host step before it queues a
    -- workspace/window move. The pending totals stay separate by axis and
    -- flush through one intent per axis.
    if axis ~= "vertical" and axis ~= "horizontal" then
        return
    end
    local validatedSteps = finiteNumber(steps)
    if validatedSteps == nil then
        return
    end
    if startsGesture == true then
        state.scrollRemainder[axis] = 0
    end
    if validatedSteps == 0 then
        return
    end

    local whole = 0
    local fraction = validatedSteps
    if validatedSteps >= 1 then
        whole = math.floor(validatedSteps)
        fraction = validatedSteps - whole
    elseif validatedSteps <= -1 then
        whole = math.ceil(validatedSteps)
        fraction = validatedSteps - whole
    end

    local dispatch = whole
    if fraction ~= 0 then
        local remainder = state.scrollRemainder[axis]
        if remainder ~= 0 and remainder * fraction < 0 then
            -- A direction reversal starts a fresh gesture residue.
            remainder = 0
        end
        remainder = remainder + fraction
        if math.abs(remainder) + SCROLL_STEP_EPSILON >= FRACTIONAL_SCROLL_STEP then
            -- One callback adds at most one fractional step. Discard the
            -- overshoot so a large frame cannot queue several moves.
            dispatch = dispatch + (remainder > 0 and 1 or -1)
            remainder = 0
        end
        state.scrollRemainder[axis] = remainder
    elseif whole ~= 0 then
        -- A pure whole-step event is a discrete wheel report. Do not carry a
        -- stale touchpad sub-step into a different device gesture.
        state.scrollRemainder[axis] = 0
    end

    if dispatch == 0 then
        return
    end
    state.pendingScroll[axis] = state.pendingScroll[axis] + dispatch
    if state.scrollFlushAt == nil then
        state.scrollFlushAt = noctalia.nowMs() + 40
        applyTickInterval()
    end
end

function onConfigChanged()
    state.icons = {}
    state.iconRetryAt = {}
    state.iconQueue = {}
    state.iconQueued = {}
    state.iconQueueHead = 1
    state.iconRenderPending = false
    state.pendingFrame = nil
    state.pendingFocus = nil
    state.pendingDrop = nil
    state.activeDropToken = nextIntentToken()
    state.dropErrorUntil = nil
    state.hoveredWindowId = nil
    if state.canonicalSnapshot ~= nil then
        state.snapshot = state.canonicalSnapshot
    end
    state.pendingCycle.workspace = nil
    state.pendingCycle.window = nil
    state.pendingScroll.vertical = 0
    state.pendingScroll.horizontal = 0
    state.scrollRemainder.vertical = 0
    state.scrollRemainder.horizontal = 0
    state.scrollFlushAt = nil
    state.nextPollAt = nil

    local currentBackend = backend()
    if currentBackend ~= state.activeBackend then
        state.backendGeneration = state.backendGeneration + 1
        state.activeBackend = currentBackend
        state.mirrorPath = nil
        state.learningMirror = false
        state.mirrorLearnDeadline = nil
        state.nextMirrorLearnAt = nil
        state.snapshot = nil
        state.canonicalSnapshot = nil
        state.lastFrame = nil
        state.polling = false
        state.activePollSeq = nil
        state.pollDeadline = nil
        state.forcePollPending = false
        state.streamLastFrameAt = nil
        state.streamResyncAt = nil
        state.streamFrameDeadline = nil
        state.streamFrameSeq = state.streamFrameSeq + 1
    end

    -- The stream command captured the old backend. There is no stop handle in
    -- this API level, so detach the old callback and let the bounded launch
    -- path establish a new subscription without resetting the runtime cap.
    if state.streamBackend ~= nil and state.streamBackend ~= currentBackend then
        state.streamGeneration = state.streamGeneration + 1
        state.streamMode = "idle"
        state.streamInstance = nil
        state.streamFrameDeadline = nil
        state.streamNextAttemptAt = nil
        state.streamLastFrameAt = nil
        state.streamResyncAt = nil
        startStream()
    end

    applyTickInterval()
    render()
    poll(true)
end

applyTickInterval()
render()
poll(true)
startStream()
applyTickInterval()
