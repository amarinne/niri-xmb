# State Stream Design

## Purpose

This document defines a persistent state path from `niri-xmb` to Noctalia.
The path replaces repeated `niri-xmb snapshot` processes.

The design keeps `niri-xmb` independent from Noctalia. The daemon remains the
source of Niri state and window actions. Noctalia remains responsible for its
widget layout, icons, styling, and pointer interaction.

## Goals

- Send state only when Niri state changes.
- Use one persistent bridge for all Noctalia widget instances.
- Keep the standalone bar and popup fully functional without Noctalia.
- Recover automatically after either process restarts.
- Bound all requests, frames, clients, queues, and waits.
- Prevent a slow client from blocking the daemon.
- Keep the newest state when events arrive faster than a client can read them.
- Preserve the existing one-shot control commands during migration.

## Non-goals

- Do not move Noctalia UI code into the daemon.
- Do not resolve application icons in the daemon.
- Do not send pointer motion to the daemon.
- Do not use the state stream as a Niri action transaction.
- Do not remove the standalone bar or popup.
- Do not add a direct Noctalia socket API until measurements show a need.

## Current Problem

Each Noctalia widget runs `niri-xmb snapshot` at a fixed interval. The default
interval is 250 ms. Two widgets can start eight processes each second while the
desktop is idle.

Each process performs these operations:

1. Start a new process.
2. Connect to the daemon socket.
3. Request a complete snapshot.
4. Serialize the complete snapshot.
5. Parse the complete snapshot in one widget.
6. Exit.

The daemon already has the newest snapshot. Repeated polling does not improve
state quality. It adds process, socket, serialization, and JSON parsing work.

## Architecture

The planned target data path has three parts, with one shared Noctalia
`[[service]]` bridge fanning out to widgets. The deployed plugin currently
declares a widget only and starts one `niri-xmb subscribe` child per widget
instance ([Noctalia plugin README](ports/noctalia-v5/plugins/niri-xmb/README.md)).

```text
Niri event stream
      |
      v
niri-xmb daemon -- one state subscription --> niri-xmb subscribe
                                                |
                                                v
                               Noctalia singleton service (planned)
                                                |
                                      noctalia.state store
                                         /             \
                                        v               v
                                  output widget    output widget
```

### niri-xmb daemon

The daemon owns these tasks:

- Read and mirror the Niri event stream.
- Build the canonical snapshot.
- Validate subscription requests.
- Publish versioned snapshot frames.
- Coalesce event bursts.
- Disconnect slow or invalid clients.
- Validate and execute user actions through the existing command path.

The daemon does not know that a subscriber is Noctalia.

### Subscription client

The `niri-xmb subscribe` command is a generic client. It owns these tasks:

- Connect to the daemon subscription.
- Write one JSON frame per line to standard output.
- Report connection loss once.
- Reconnect with bounded exponential backoff.
- Pass the new full snapshot after reconnection.
- Continue running while the daemon restarts.

This command makes the transport useful for scripts and other local clients.

### Noctalia singleton service (planned)

In the planned shared-service architecture, the plugin adds one `[[service]]`
entry that runs once for the complete plugin instead of once per widget. For
current per-widget runtime behavior, read
[Noctalia plugin README](ports/noctalia-v5/plugins/niri-xmb/README.md).

The planned service owns these tasks:

- Start one `niri-xmb subscribe` process.
- Decode and validate each stream envelope.
- Store the latest snapshot in `noctalia.state`.
- Store connection status in `noctalia.state`.
- Restart the stream process if the process exits unexpectedly.
- Log a changed error once instead of logging each retry.

Each widget reads and watches the shared state. Each widget filters the snapshot
for its configured output and renders only when useful state changes.

Noctalia plugin services require plugin API 17 or later. The current plugin uses
API 16. The migration must update the manifest after the target Noctalia build
supports the required API.

## Responsibility Boundaries

| Component | Responsibility |
| --- | --- |
| Niri | Compositor state and compositor actions |
| `niri-xmb` daemon | Canonical state mirror, action validation, drop planning, action execution, and generic subscriptions |
| `niri-xmb subscribe` | Persistent connection, reconnect, and line stream output |
| Noctalia service (planned) | One stream process and fanout through shared plugin state (current deployed plugin runs one stream per widget; [Noctalia plugin README](ports/noctalia-v5/plugins/niri-xmb/README.md)) |
| Noctalia widget | Output selection, icons, style, hover state, and drag presentation |
| Noctalia drag host | Pointer-rate target tracking and live layout preview |

The daemon must not depend on Noctalia. Noctalia can stop, restart, or remain
uninstalled without changing daemon behavior.

## Socket Request

Version 1 uses the existing protected Unix socket. It adds this request:

```text
subscribe 1
```

The client sends one request line and keeps the connection open for the
subscription lifetime. It must not close its write half: the daemon reads a
request line, and its subscriber EOF watcher treats a read EOF as a full
disconnect. One-shot clients may still omit the newline and close their write
half after the request.

Version 1 sends all outputs. Output filtering can be added in a later protocol
version if measurements show a benefit.

The existing request limit remains 4 KiB. The server rejects extra fields,
unsupported versions, invalid UTF-8, and requests that exceed the limit.

## Stream Protocol

The daemon uses newline-delimited JSON, also called NDJSON. Each line contains
one complete JSON object. JSON escaping prevents window titles from creating
extra protocol lines.

Every daemon frame includes these fields:

- `type`: Frame type.
- `protocol`: Stream protocol version.
- `instance`: Unique daemon start identifier.

### Hello frame

The daemon sends a hello frame first:

```json
{"type":"hello","protocol":1,"schema":1,"instance":"6cb76367-2b8d-4d69-b349-141c1813d3b6"}
```

The `schema` field identifies the nested snapshot schema. The `instance` value
changes each time the daemon starts. A client must discard generation
assumptions when this value changes.

### Snapshot frame

The daemon sends a full snapshot immediately after the hello frame:

```json
{"type":"snapshot","protocol":1,"schema":1,"instance":"6cb76367-2b8d-4d69-b349-141c1813d3b6","generation":42,"snapshot":{"focused_window":101,"outputs":[]}}
```

The daemon then sends a snapshot only when the canonical generation changes.
A client must replace its canonical snapshot as one atomic operation.

Version 1 uses full snapshots. It does not use patches. Full snapshots make
reconnect, skipped generations, and latest-value delivery safe and simple.

### Error frame

The daemon can send a structured error before it closes the connection:

```json
{"type":"error","protocol":1,"instance":"6cb76367-2b8d-4d69-b349-141c1813d3b6","code":"frame_too_large","message":"snapshot frame exceeds 262144 bytes","retryable":false}
```

The client must validate `type`, `protocol`, `instance`, `generation`, and the
snapshot object. The client must ignore unknown optional fields. The client must
reject unsupported protocol or snapshot schema versions.

## Client Connection Frames

The `niri-xmb subscribe` client adds local connection frames to its standard
output. These frames are not sent by the daemon.

Example disconnect frame:

```json
{"type":"connection","protocol":1,"connected":false,"reason":"daemon socket closed"}
```

The client writes this frame once for each connection-state change. It does not
repeat the same error on each retry. A new daemon hello frame indicates that the
connection is active again.

## Bounds

Use these initial bounds:

| Item | Bound |
| --- | --- |
| Request size | 4 KiB |
| Active state subscribers | 8 |
| Serialized daemon stream frame (deployed) | 256 KiB |
| Noctalia `runStream` line (deployed) | 64 KiB |
| Pending state per subscriber | One latest snapshot |
| Event coalescing interval | At most 16 ms |
| Subscriber socket write timeout | 500 ms |
| Initial reconnect delay | 100 ms |
| Maximum reconnect delay | 2 seconds |
| Reconnect jitter | Up to 10 percent |

Deployed limits differ across the boundary: the daemon caps each serialized
stream frame at 256 KiB, while Noctalia drops any `runStream` line above
64 KiB. When an initial snapshot exceeds 64 KiB, polling fallback stays active
until a snapshot arrives. On an active stream, a dropped oversized frame can
delay widget recovery by up to 30 seconds until the periodic mirror resync
reads the snapshot file. A shared 256 KiB frame limit on both ends is planned
for Phase 2. Do not depend on silent line truncation for normal-sized
snapshots.

If one serialized snapshot exceeds 256 KiB, the daemon sends `frame_too_large`
and closes that subscriber. The daemon continues to serve commands and other
subscribers. A later schema can add bounded chunks if real snapshots reach this
limit.

## Latest-value Semantics

The state stream transports current state, not an audit log. A client does not
need every intermediate generation.

Each subscriber tracks its last sent generation. The publisher stores one
shared reference to the newest serialized frame. When a subscriber becomes
ready, it sends the newest frame and skips older unsent frames.

Example:

```text
Daemon publishes: 42, 43, 44, 45
Slow client reads: 42, 45
```

This behavior is correct because frame 45 is a full snapshot. It prevents an
unbounded queue during a Niri event burst.

Do not create an unbounded channel for each subscriber. Use a dirty flag,
generation counter, watch primitive, or bounded replaceable slot.

## Serialization and Fanout

The daemon serializes a snapshot only when at least one subscriber exists. It
serializes one compact frame for each published generation. All subscribers
share that frame.

Do not serialize separately for each subscriber. Do not perform slow socket
writes in the Wayland or controller loop.

Use separate subscription writer tasks or threads. A subscription must not use
one of the bounded one-shot command workers for its complete lifetime.

The Noctalia service receives one frame and publishes one shared snapshot value.
Widgets must not start their own subscription processes.

## Backpressure

Each subscription writer waits for a newer generation. It reads the newest
shared frame when it can write.

Apply these rules:

1. Keep only the newest unsent snapshot.
2. Set a 500 ms socket write timeout.
3. Close a subscriber after a write timeout or broken pipe.
4. Keep the daemon and command socket responsive.
5. Let the client reconnect and receive a fresh full snapshot.

Do not retry a blocked write in the daemon. A local client that cannot read one
bounded frame in 500 ms is not healthy.

## Lifecycle and Reconnect

### Daemon is not running

The subscription client stays active. It writes one disconnected frame and
tries to connect again.

Use exponential backoff with jitter:

```text
100 ms, 250 ms, 500 ms, 1 second, 2 seconds
```

Keep subsequent delays at 2 seconds until a connection succeeds.

### Daemon starts

The client connects and sends the subscription request. The daemon sends a
hello frame and one full snapshot. The Noctalia service replaces its shared
state and marks the connection active.

### Daemon restarts

The old socket reaches end-of-file. The client reports the disconnected state
once and reconnects. The new hello frame contains a new `instance` value. The
next full snapshot replaces all stale state.

### Noctalia restarts

The plugin service starts one new subscription process. The daemon immediately
sends a hello frame and full snapshot. Widget instances read the same shared
state.

### Stream process exits

At this API level `noctalia.runStream` provides neither an exit callback nor a
stop handle. The widget appends a private `stream_end` frame to the command, so
an exited subscribe client is observable, and it caps relaunches per entry
runtime. The host still stops the child when the entry reloads or exits.

`runStream` also accepts only a shell command string here. Build it from
shell-quoted values and never interpolate snapshot data or window titles.

## Noctalia Shared State

Use at least these plugin state keys:

- `snapshot`: Latest validated full snapshot.
- `connection`: Connection state, daemon instance, last error, and stale flag.

The service sets `stale = true` after disconnection. It keeps the last snapshot
during a short restart. Widgets can continue to show the last state with a
small error indicator. The next full snapshot clears the stale flag.

A widget must render only after one of these changes:

- Its target output changes.
- Relevant output state changes.
- Connection or stale state changes.
- Widget configuration changes.
- Local hover or drag presentation changes.

The widget must not use a periodic snapshot poll while the stream is healthy.

## Polling Fallback

Keep a temporary polling fallback during migration. Use the fallback only when
the stream API or plugin service is unavailable.

Use an interval of at least two seconds. Stop fallback polling immediately when
the stream becomes healthy. Remove the fallback after all supported Noctalia
builds provide the required service and stream APIs.

## Security and Validation

The state stream is local, but it carries window titles and accepts a control
socket connection. Apply these controls:

- Keep the socket in `XDG_RUNTIME_DIR`.
- Keep socket permissions at `0600`.
- Keep the existing instance lock and safe stale-socket checks.
- Reject symbolic-link replacement and non-socket paths.
- Check `SO_PEERCRED` where supported. Require the peer user ID to equal the
  daemon user ID.
- Limit request size to 4 KiB.
- Limit active subscribers to eight.
- Limit each output frame to 256 KiB.
- Reject invalid UTF-8 and unsupported protocol versions.
- Validate every numeric field as finite and in range.
- Escape all JSON strings through the serializer.
- Shell-quote every value in the stream command string. `runStream` has no
  argument-vector form at this API level.
- Do not expose the socket outside the user session.
- Do not log complete snapshots or window titles by default.

If the subscriber limit is full, return a structured busy error and close the
new connection. Do not remove an existing subscriber.

## Drop Timing Relationship

The state stream removes polling delay. It does not solve the current drop race
by itself.

The current plugin renders an optimistic order and waits `sleep 0.016` before
it sends the drop command. Replace this time delay with a Noctalia committed-
frame acknowledgement.

Use this sequence:

1. Show a live insertion gap while the pointer moves.
2. Keep the preview and gap when the pointer is released.
3. Apply the optimistic widget tree once.
4. Reconcile, lay out, draw, and commit the new Wayland buffer.
5. Invoke an `afterNextCommittedFrame` callback.
6. Send the drop command from that callback.
7. Clear the optimistic overlay when the state stream confirms the result.
8. Replace the overlay with canonical state after failure or timeout.

This acknowledgement depends on an actual buffer commit. It does not depend on
refresh rate, CPU speed, or a guessed frame duration.

Pointer-rate gap animation belongs in the Noctalia drag host. Do not send drag
motion through the state stream.

## Migration Plan

### Phase 1: Daemon subscription

- Add protocol version and daemon instance identifiers.
- Add the `subscribe 1` socket request.
- Add the bounded latest-value publisher.
- Add separate subscription writers.
- Add frame, client, timeout, and request bounds.
- Add `niri-xmb subscribe` with reconnect behavior.
- Keep all existing one-shot commands unchanged.
- Add protocol and slow-client tests.

### Phase 2: Noctalia transport support

- Add argument-vector support to `noctalia.runStream`.
- Add a stream exit callback.
- Raise the bounded line limit to 256 KiB or add bounded framing.
- Confirm that service teardown stops the child process.
- Test invalid lines, oversized lines, and unexpected process exit.

### Phase 3: Singleton bridge

- Raise the plugin API version to 17 or later.
- Add one `[[service]]` entry.
- Start one subscription process from the service.
- Publish snapshot and connection values through `noctalia.state`.
- Change widgets to use `state.get` and `state.watch`.
- Keep a two-second polling fallback.

### Phase 4: Remove normal polling

- Measure process starts, idle CPU, and update latency.
- Confirm one stream for multiple widgets.
- Disable periodic polling when the stream is healthy.
- Remove the polling interval setting after the compatibility period.

### Phase 5: Drop preview and commit acknowledgement

- Add horizontal insertion-gap expansion to the Noctalia drag host.
- Lift the dragged item from its old layout slot.
- Keep preview state after pointer release.
- Add committed-frame acknowledgement.
- Remove `sleep 0.016`.
- Reconcile optimistic state against streamed canonical state.

### Phase 6: Action completion

- Add a request identifier and base generation to drop requests.
- Return the completed action step and structured error.
- Restore focus and cursor after safe failure paths.
- Confirm the result through the canonical event stream.
- Remove poll-count-based pending-drop suppression.

### Phase 7: Optional direct socket host API

Measure the persistent bridge process first. Add a direct Noctalia Unix-socket
API only if the bridge has material CPU, memory, or lifecycle cost.

A single sleeping bridge process is simple and keeps a useful generic command.
Do not add a direct API only to remove one idle process.

## Acceptance Criteria

### Daemon

- The standalone bar and popup work when Noctalia is not running.
- The daemon serializes no stream frame when no subscriber exists.
- The daemon serializes one frame per published generation for all subscribers.
- A Niri event burst does not create an unbounded queue.
- A slow subscriber cannot block the controller loop or command clients.
- The ninth subscriber receives a bounded busy error.
- An oversized request or frame cannot cause unbounded memory growth.
- A different user cannot subscribe through the protected socket.

### Protocol

- A subscriber receives hello, then one full snapshot.
- Each frame is valid compact JSON on one line.
- Generation skips are safe because every state frame is complete.
- A daemon restart changes the instance identifier.
- Unsupported protocol and schema versions fail clearly.
- Invalid or oversized frames fail without affecting other clients.

### Reconnect

- Starting the client before the daemon works.
- Restarting the daemon does not require a Noctalia restart.
- Restarting Noctalia does not require a daemon restart.
- The client reports one disconnect state per outage.
- Reconnect sends a new hello and complete current snapshot.
- The last snapshot remains available as stale during a short outage.

### Noctalia

- Two or more widgets use one subscription process.
- Healthy operation starts no periodic snapshot processes.
- Each widget can target a different output.
- Widget removal does not stop the shared stream while other widgets remain.
- Service teardown stops its stream process.
- Stream process failure triggers a bounded restart.

### Performance

- Idle operation creates zero periodic `niri-xmb snapshot` processes.
- State update latency is event-driven and normally below one display frame.
- Multiple rapid generations deliver the newest complete state.
- CPU use does not grow with the configured polling frequency.

### Drop integration

- A visible insertion gap opens before pointer release.
- Other items move away from the insertion target during the drag.
- Drop execution starts only after the optimistic frame is committed.
- Drop timing starts no external `sleep` process.
- Failure restores canonical streamed state without hiding unrelated updates.
