import {
  AddComputer,
  Receive,
  ordered,
  NearbyList,
  NetworkList,
  LanSetup,
  networkAction,
} from "./OfficeLan";
import {
  useState,
  useEffect,
  useRef,
  useCallback,
  useLayoutEffect,
  ReactNode,
} from "react";
import { createRoot } from "react-dom/client";
import { listen } from "@tauri-apps/api/event";
import {
  QrCode,
  Plus,
  Monitor,
  Pencil,
  Trash2,
  Settings2,
  Network,
  WifiOff,
  ChevronRight,
  Copy,
  Check,
  X,
  ShieldCheck,
  LoaderCircle,
  PauseCircle,
  AlertCircle,
  ArrowLeft,
} from "lucide-react";
import Artwork from "./Artwork";
import {
  Access,
  Device,
  Invite,
  Op,
  Pair,
  readable,
  send,
  Snapshot,
} from "./api";
import "./style.css";

type Page =
  | { kind: "home" | "settings" | "id" | "add" | "tray" }
  | { kind: "edit" | "delete" | "reconnect" | "locked"; item: Device }
  | { kind: "revoke"; item: Access };
function Modal({
  title,
  children,
  close,
}: {
  title: string;
  children: ReactNode;
  close: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const node = ref.current!;
    node.showModal();
    const target = node.querySelector<HTMLElement>("[data-initial]");
    target?.focus();
    if (target instanceof HTMLInputElement) target.select();
    return () => node.close();
  }, []);
  return (
    <dialog
      ref={ref}
      aria-labelledby="title"
      onCancel={(e) => {
        e.preventDefault();
        close();
      }}
    >
      <div className="modal-head">
        <h2 id="title">{title}</h2>
        <button className="icon" aria-label="Close" onClick={close}>
          <X />
        </button>
      </div>
      {children}
    </dialog>
  );
}
const Spin = () => <LoaderCircle className="spin" aria-hidden />;
const statusName: Record<string, string> = {
  Revoked: "Access removed",
  Changed: "Check identity",
  Update: "Update needed",
  Unavailable: "Unavailable",
};
const scope =
  "Can see your screen, use your keyboard and mouse, and copy text and files both ways while connected.";
function Identity({
  s,
  close,
  act,
  revoke,
}: {
  s: Snapshot;
  close: () => void;
  act: (op: Op) => Promise<boolean>;
  revoke: (x: Access) => void;
}) {
  const [qr, setQR] = useState<Invite>();
  const [remaining, seconds] = useState(0);
  const [copied, mark] = useState(false);
  const [error, fail] = useState("");
  const [generation, setGeneration] = useState(0);
  useEffect(() => {
    let alive = true,
      timer: number;
    send<Invite>({ type: "invite" })
      .then((q) => {
        if (!alive) return;
        setQR(q);
        seconds(q.seconds);
        const end = Date.now() + q.seconds * 1000;
        timer = window.setInterval(() => {
          const r = Math.max(0, Math.ceil((end - Date.now()) / 1000));
          seconds(r);
          if (!r) {
            setQR(undefined);
            window.clearInterval(timer);
            void send({ type: "dismiss_invite" });
          }
        }, 500);
      })
      .catch((e) => fail(String(e)));
    return () => {
      alive = false;
      window.clearInterval(timer);
      void send({ type: "dismiss_invite" });
    };
  }, [generation]);
  return (
    <>
      <div className="identity">
        <strong>{s.name}</strong>
        <div className="code">{readable(s.id)}</div>
        <div className="invitation">
          {qr ? (
            <svg
              className="qr"
              shapeRendering="crispEdges"
              role="img"
              aria-label="Five-minute pairing invitation"
              viewBox={[-4, -4, qr.size + 8, qr.size + 8].join(" ")}
            >
              <path
                fill="#000"
                d={qr.modules
                  .map((on, i) =>
                    on
                      ? "M" +
                        (i % qr.size) +
                        " " +
                        Math.floor(i / qr.size) +
                        "h1v1h-1z"
                      : "",
                  )
                  .join("")}
              />
            </svg>
          ) : (
            <button onClick={() => setGeneration((g) => g + 1)}>
              Refresh QR
            </button>
          )}
          <div className="invitation-actions">
            <div className="minor">
              {error ||
                (qr
                  ? "QR expires in " +
                    Math.floor(remaining / 60) +
                    ":" +
                    String(remaining % 60).padStart(2, "0")
                  : "Your typed ID still works.")}
            </div>
            <button
              data-initial
              className="secondary"
              onClick={async () => {
                if (await act({ type: "copy_id" })) {
                  mark(true);
                  window.setTimeout(() => mark(false), 2200);
                }
              }}
            >
              {copied ? <Check /> : <Copy />}
              {copied ? "Copied" : "Copy ID"}
            </button>
          </div>
        </div>
        <p>Share your ID only with people you trust.</p>
        <Receive s={s} act={act} />
      </div>
      <details>
        <summary>
          <ChevronRight />
          Who can access this computer <span>{s.access.length}</span>
        </summary>
        {!s.access.length && <p>No computers have been approved.</p>}
        {s.access.map((a) => (
          <div className="person" key={a.grant}>
            <div>
              <b>{a.name}</b>
              <small>{readable(a.id)}</small>
              <small>
                {a.last
                  ? "Last connected " +
                    new Date(a.last * 1000).toLocaleDateString()
                  : "Never connected"}
              </small>
            </div>
            <button className="danger" onClick={() => revoke(a)}>
              Revoke
            </button>
          </div>
        ))}
      </details>
      <div className="actions">
        <button data-initial className="primary" onClick={close}>
          Done
        </button>
      </div>
    </>
  );
}
function PairTimer({ remaining }: { remaining: number }) {
  const [seconds, setSeconds] = useState(Math.ceil(remaining / 1000));
  useEffect(() => {
    const end = performance.now() + remaining;
    const update = () =>
      setSeconds(Math.max(0, Math.ceil((end - performance.now()) / 1000)));
    update();
    const timer = window.setInterval(update, 250);
    return () => window.clearInterval(timer);
  }, [remaining]);
  return (
    <span role="timer" className="pair-timer" data-urgent={seconds <= 10}>
      {seconds > 0 ? seconds + "s left" : "Expired"}
    </span>
  );
}
function Pairing({ p, decide }: { p: Pair; decide: (v: boolean) => void }) {
  if (p.step === "looking")
    return (
      <>
        <p className="search">
          <Spin />
          Looking for this computer…
        </p>
        <p className="code small">{readable(p.id)}</p>
        <div className="actions">
          <button data-initial onClick={() => decide(false)}>
            Cancel
          </button>
        </div>
      </>
    );
  return (
    <>
      {p.incoming ? (
        <p className="prompt">
          Allow <b>{p.name}</b> to control this computer now and in future
          sessions?
        </p>
      ) : (
        <p>
          Compare this code with the one on <b>{p.name}</b>.
        </p>
      )}
      <div className="pair-details minor">
        <span>{readable(p.id)}</span>
        <PairTimer remaining={p.remaining_ms} />
      </div>
      <div className="verify code">{p.code}</div>
      {p.step === "waiting" ? (
        <p className="search">
          <Spin />
          <span>
            {p.incoming ? (
              <>
                Waiting for <b>Codes match</b> on {p.name}.
              </>
            ) : (
              <>
                Waiting for <b>Allow future access</b> on {p.name}.
              </>
            )}
          </span>
        </p>
      ) : (
        <p>
          {p.incoming ? (
            scope
          ) : (
            <>
              If the codes are identical, select <b>Codes match</b> here and{" "}
              <b>Allow future access</b> on the other PC.
            </>
          )}
        </p>
      )}
      <div className="actions">
        <button data-initial onClick={() => decide(false)}>
          {p.incoming ? "Deny" : "Cancel"}
        </button>
        {p.step === "verify" && (
          <button className="primary" onClick={() => decide(true)}>
            {p.incoming ? "Allow future access" : "Codes match"}
          </button>
        )}
      </div>
    </>
  );
}
function App() {
  const [s, set] = useState<Snapshot>();
  const [page, go] = useState<Page>({ kind: "home" });
  const [error, fail] = useState("");
  const [id, enter] = useState("");
  const [address, setAddress] = useState("");
  const [selected, select] = useState("");
  const [name, rename] = useState("");
  const [submitting, submit] = useState(false);
  const add = useRef<HTMLButtonElement>(null);
  const refresh = useCallback(async () => {
    try {
      const next = await send<Snapshot>({ type: "snapshot" });
      set((cur) => (!cur || cur.revision <= next.revision ? next : cur));
    } catch (e) {
      fail(String(e));
    }
  }, []);
  useEffect(() => {
    const unsub = Promise.all([
      listen("changed", refresh),
      listen("tray_hint", () => {
        go({ kind: "tray" });
        fail("");
      }),
      listen("hiding", () => {
        go({ kind: "home" });
        fail("");
      }),
    ]);
    unsub.then(refresh).catch((e) => fail(String(e)));
    window.addEventListener("focus", refresh);
    return () => {
      void unsub.then((list) => list.forEach((u) => u()));
      window.removeEventListener("focus", refresh);
    };
  }, [refresh]);
  useEffect(() => {
    if (s && !s.devices.length && !s.pair && page.kind === "home")
      add.current?.focus();
  }, [s?.devices.length, page.kind, s?.pair?.request]);
  useEffect(() => {
    if (s?.pair || s?.active?.host) {
      go({ kind: "home" });
      fail("");
    }
  }, [s?.pair?.request, s?.active?.host]);
  async function act(op: Op) {
    fail("");
    try {
      await send(op);
      await refresh();
      return true;
    } catch (e) {
      fail(String(e));
      return false;
    }
  }
  const open = (p: Page) => {
    fail("");
    go(p);
  };
  const close = () => open({ kind: "home" });
  if (!s)
    return (
      <div className="startup">
        {error ? (
          <>
            <AlertCircle />
            {error}
            <button onClick={refresh}>Retry</button>
          </>
        ) : (
          <Spin />
        )}
      </div>
    );
  const pair = s.pair;
  const locked =
    page.kind === "locked"
      ? s.devices.find((d) => d.grant === page.item.grant)
      : undefined;
  const title = pair
    ? pair.incoming
      ? "Incoming request"
      : pair.step === "looking"
        ? "Add Device"
        : "Verify computer"
    : {
        home: "",
        id: "My ID",
        settings: "Settings",
        add: "Add Device",
        reconnect: "Reconnect",
        locked:
          locked?.status === "Online" ? "Ready to connect" : "Windows sign-in",
        edit: "Edit device",
        delete: "Remove device",
        revoke: "Revoke access",
        tray: "Keep running in the tray?",
      }[page.kind];
  const decide = (yes: boolean) =>
    pair && void act({ type: "decide", request: pair.request, yes });
  const blocked = !!s.active?.host;
  const connect = (d: Device) => {
    select(d.grant);
    if (!s.active && d.status === "Locked") {
      open({ kind: "locked", item: d });
      return;
    }
    if (!s.active && d.nearby_ip) {
      void act({ type: "open", grant: d.grant, address: d.nearby_ip });
      return;
    }
    if (!s.active && d.status === "Offline" && d.last_ip) {
      setAddress(d.last_ip);
      open({ kind: "reconnect", item: d });
      return;
    }
    if (
      !["Online", "Connecting", "Checking"].includes(d.status) &&
      s.active?.grant !== d.grant
    ) {
      fail(d.hint);
      return;
    }
    void act({ type: "open", grant: d.grant });
  };
  const dismiss = () => {
    fail("");
    if (s.notice) void act({ type: "dismiss" });
  };
  const available = [
    ...new Set(s.adapters.filter((a) => a.listening).map((a) => a.kind)),
  ];
  const inactive = ordered(s.adapters).find((a) => !a.listening);
  const networkLabel =
    inactive && inactive.kind !== "Hyper-V"
      ? inactive.kind + " · incoming off"
      : !s.lan
        ? s.outbound
          ? "Outgoing only"
          : inactive
            ? "Choose a network"
            : "No local network"
        : inactive
          ? available.join(" + ") + " · " + inactive.kind + " off"
          : available.join(" + ") || "Local network";
  const list = s.devices;
  const notice = error || s.notice;
  const dialog = !!pair || page.kind !== "home";
  return (
    <main>
      <header>
        <h1>Devices</h1>
        <div className="buttons">
          <button
            disabled={blocked}
            className="secondary"
            onClick={() => open({ kind: "id" })}
          >
            <QrCode />
            My ID
          </button>
          <button
            disabled={!!s.active}
            ref={add}
            className="primary"
            onClick={() => {
              enter("");
              setAddress("");
              open({ kind: "add" });
            }}
          >
            <Plus />
            Add Device
          </button>
        </div>
      </header>
      {s.active && (
        <section className="sharing">
          <div>
            <b>{s.active.name}</b>
            <small>
              {blocked && s.active.phase === "Connected"
                ? "Controlling this computer"
                : s.active.phase}
            </small>
          </div>
          {!blocked && s.active.phase === "Connected" && (
            <button
              aria-label="Show remote desktop"
              onClick={() => act({ type: "open", grant: s.active!.grant })}
            >
              Show
            </button>
          )}
          <button
            className="danger"
            onClick={() => act({ type: "disconnect" })}
          >
            {blocked ? "Stop" : "Disconnect"}
          </button>
        </section>
      )}
      <section className="scroll" aria-label="Computers">
        {s.nearby.length > 0 && (
          <NearbyList
            pcs={s.nearby}
            busy={submitting || !!s.active || !!pair}
            pair={async (pc) => {
              if (submitting) return;
              enter(readable(pc.id));
              setAddress(pc.ip);
              submit(true);
              await act({ type: "begin", id: pc.id, address: pc.ip });
              submit(false);
            }}
          />
        )}
        {list.length > 0 &&
          (s.nearby.length > 0 || s.network_devices.length > 0) && (
            <div className="group-title">
              <Monitor /> Saved <span>{list.length}</span>
            </div>
          )}
        {!list.length && !s.nearby.length && !s.network_devices.length ? (
          <div className="empty">
            <Artwork />
            <h2>
              {s.automatic_discovery && s.adapters.length
                ? "Looking for nearby PCs"
                : "No devices yet"}
            </h2>
            <p>
              {s.automatic_discovery && s.adapters.length ? (
                <>
                  Open Local Connect on the other PC.
                  <br />
                  Network devices appear here. Pair becomes available when the
                  other PC replies.
                </>
              ) : (
                <>
                  Use <b>Add Device</b> to connect by ID or find a PC.
                </>
              )}
            </p>
          </div>
        ) : (
          list.map((d, i) => {
            const suffix = list.some(
              (x) =>
                x.grant !== d.grant &&
                x.name.toLowerCase() === d.name.toLowerCase(),
            );
            const text = d.nearby_ip
              ? "Nearby"
              : statusName[d.status] || d.status;
            const active =
              s.active?.grant === d.grant && s.active.phase === "Connected";
            return (
              <div
                key={d.grant}
                className={"row" + (selected === d.grant ? " selected" : "")}
              >
                <button
                  id={"row-" + d.grant}
                  className="device"
                  title={
                    d.status === "Online" ? "Double-click to connect" : d.hint
                  }
                  aria-label={d.name + ", " + readable(d.id) + ", " + text}
                  aria-pressed={selected === d.grant}
                  onClick={() => {
                    select(d.grant);
                    fail("");
                  }}
                  onDoubleClick={() => connect(d)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      if (!e.repeat) connect(d);
                    }
                    if (e.key === "ArrowUp" || e.key === "ArrowDown") {
                      e.preventDefault();
                      const next = list[i + (e.key === "ArrowDown" ? 1 : -1)];
                      if (next) {
                        select(next.grant);
                        document.getElementById("row-" + next.grant)?.focus();
                      }
                    }
                  }}
                >
                  <span className="computer">
                    <Monitor />
                  </span>
                  <div className="label">
                    <div className="name">
                      <span title={d.name}>{d.name}</span>
                      {suffix && <small>· {d.id.slice(-4)}</small>}
                    </div>
                    <span className={"status " + d.status}>
                      {!d.nearby_ip &&
                      ["Connecting", "Checking"].includes(d.status) ? (
                        <Spin />
                      ) : (
                        <i />
                      )}
                      {active ? "Connected" : text}
                    </span>
                  </div>
                </button>
                <button
                  disabled={blocked}
                  className="icon"
                  title="Edit"
                  aria-label={"Edit " + d.name}
                  onClick={() => {
                    rename(d.name);
                    open({ kind: "edit", item: d });
                  }}
                >
                  <Pencil />
                </button>
                <button
                  disabled={blocked}
                  className="icon delete"
                  title="Remove"
                  aria-label={"Remove " + d.name}
                  onClick={() => open({ kind: "delete", item: d })}
                >
                  <Trash2 />
                </button>
              </div>
            );
          })
        )}
        {!!s.network_devices.length && (
          <NetworkList s={s} busy={submitting || !!pair || !!s.active} />
        )}
        <LanSetup s={s} act={act} details={() => open({ kind: "id" })} />
      </section>
      {!dialog && notice && (
        <div className="notice" role="status">
          <div>
            {notice}
            {!error && id && s.retry_pairing && !s.active && (
              <button className="text" onClick={() => open({ kind: "add" })}>
                Retry
              </button>
            )}
          </div>
          <button className="icon" aria-label="Dismiss" onClick={dismiss}>
            <X />
          </button>
        </div>
      )}
      <footer>
        <button className="network" onClick={() => open({ kind: "settings" })}>
          {s.paused ? (
            <PauseCircle />
          ) : s.lan || s.outbound ? (
            <Network />
          ) : (
            <WifiOff />
          )}
          {s.paused ? "Incoming access paused" : networkLabel}
        </button>
        <button
          className="icon"
          aria-label="Settings"
          title="Settings"
          onClick={() => open({ kind: "settings" })}
        >
          <Settings2 />
        </button>
      </footer>
      {dialog && (
        <Modal
          key={pair?.request || page.kind}
          title={title}
          close={() => (pair ? decide(false) : close())}
        >
          {pair ? (
            <Pairing p={pair} decide={decide} />
          ) : page.kind === "id" ? (
            <Identity
              s={s}
              act={act}
              close={close}
              revoke={(item) => open({ kind: "revoke", item })}
            />
          ) : page.kind === "settings" ? (
            <>
              {s.last_session && (
                <section className="session-stats" aria-label="Last session">
                  <b>
                    Last session · {s.last_session.host ? "Sharing" : "Viewing"}
                  </b>
                  <div>
                    {s.last_session.format} · {s.last_session.seconds}s
                  </div>
                  <div>
                    {s.last_session.frames} frames{" "}
                    {s.last_session.host ? "sent" : "displayed"} ·{" "}
                    {s.last_session.average} FPS avg
                  </div>
                  {s.last_session.best_five != null && (
                    <div>Best 5 seconds · {s.last_session.best_five} FPS</div>
                  )}
                  <div>
                    Input {s.last_session.host ? "accepted" : "sent"} ·{" "}
                    {[
                      s.last_session.pointer_used && "Mouse",
                      s.last_session.keyboard_used && "Keyboard",
                    ]
                      .filter(Boolean)
                      .join(", ") || "None"}
                  </div>
                  <div>
                    Text copies · {s.last_session.sent_text} sent ·{" "}
                    {s.last_session.received_text} received
                  </div>
                  <div>
                    Files · {s.last_session.sent_files} sent ·{" "}
                    {s.last_session.received_files} received
                  </div>
                </section>
              )}
              <h3 className="network-head">
                <ShieldCheck /> Networks
              </h3>
              <p className="network-copy">
                {s.adapters.length
                  ? "On enabled networks, nearby PCs can see your PC name and ID and send pairing requests."
                  : "Connect to Wi-Fi, Ethernet or a Hyper-V switch with a local IPv4 address."}
              </p>
              <div className="adapters">
                {ordered(s.adapters).map((a) => (
                  <div className="adapter" key={a.ip}>
                    <div>
                      <b title={a.alias}>{a.kind}</b>{" "}
                      <small>· {a.profile}</small>
                      <div className="ip">
                        {a.ip}/{a.prefix}
                      </div>
                    </div>
                    {a.automatic ? (
                      <span className={a.listening ? "ready" : ""}>
                        {a.listening ? "Active" : "Unavailable"}
                      </span>
                    ) : (
                      <button
                        disabled={!!s.active}
                        className={a.enabled ? "secondary" : "primary"}
                        aria-pressed={a.enabled}
                        onClick={() =>
                          act({
                            type: "network",
                            ip: a.ip,
                            index: a.index,
                            network: a.network,
                            value: !a.enabled,
                          })
                        }
                      >
                        {networkAction(a)}
                      </button>
                    )}
                  </div>
                ))}
              </div>
              {s.adapters.some((a) => !a.automatic) && (
                <p className="network-copy">
                  A remembered LAN reconnects after restart. Forget it here to
                  stop receiving requests there.
                </p>
              )}
              {s.remembered_lans > 0 && (
                <button
                  className="text"
                  disabled={!!s.active}
                  onClick={() => act({ type: "forget_lans" })}
                >
                  Forget all remembered LANs ({s.remembered_lans})
                </button>
              )}
              <label className="option">
                <input
                  type="checkbox"
                  checked={s.automatic_discovery}
                  onChange={(e) =>
                    act({
                      type: "automatic_discovery",
                      value: e.target.checked,
                    })
                  }
                />
                Find nearby PCs automatically
              </label>
              <p className="network-copy">
                While Devices is open, show Windows network neighbors on
                Ethernet, Wi-Fi and Hyper-V. Check for Local Connect even when
                incoming access is off. On trusted physical LANs with up to 254
                hosts, a local ping refreshes the list. Discovery results stay
                in memory.
              </p>
              <label className="option">
                <input
                  type="checkbox"
                  checked={s.paused}
                  disabled={blocked && !s.paused}
                  onChange={(e) =>
                    act({ type: "pause", value: e.target.checked })
                  }
                />
                Pause incoming access
              </label>
              {!s.portable && (
                <label className="option">
                  <input
                    type="checkbox"
                    checked={s.startup}
                    disabled={blocked}
                    onChange={(e) =>
                      act({ type: "startup", value: e.target.checked })
                    }
                  />
                  Start at Windows sign-in
                </label>
              )}
              <p>
                Approved computers can connect while you’re signed in, awake and
                unlocked. Manage access in <b>My ID</b>.
              </p>
              <div className="actions">
                <button
                  className="danger"
                  onClick={() => void send({ type: "quit" })}
                >
                  Quit app
                </button>
                <button data-initial className="primary" onClick={close}>
                  Done
                </button>
              </div>
            </>
          ) : page.kind === "add" ? (
            <AddComputer
              s={s}
              id={id}
              address={address}
              enter={enter}
              setAddress={setAddress}
              fail={fail}
              close={close}
              done={async (existing) => {
                if (existing) {
                  select(existing);
                  window.setTimeout(
                    () => document.getElementById("row-" + existing)?.focus(),
                    30,
                  );
                }
                await refresh();
                close();
              }}
            />
          ) : page.kind === "locked" ? (
            <>
              {locked?.status === "Online" ? (
                <p>
                  <b>{locked.name}</b> is unlocked. You can now use Local
                  Connect.
                </p>
              ) : locked?.status === "Locked" ? (
                <>
                  <p>
                    <b>{locked.name}</b> is locked. Unlock it there, or sign in
                    with Windows Remote Desktop in a separate window.
                  </p>
                  <p className="minor">
                    Remote Desktop must already be enabled on the other PC.
                    Windows Home cannot host it. Check the PC and its
                    certificate before signing in. Local Connect never receives
                    your password.
                  </p>
                  {locked.last_ip && (
                    <p>
                      <b>{locked.name}</b> · {locked.last_ip}
                    </p>
                  )}
                </>
              ) : (
                <p>
                  Device status changed. Check the saved computer and try again.
                </p>
              )}
              <div className="actions">
                <button data-initial onClick={close}>
                  Cancel
                </button>
                {locked?.status === "Online" ? (
                  <button
                    className="primary"
                    onClick={() => {
                      close();
                      connect(locked);
                    }}
                  >
                    Connect
                  </button>
                ) : locked?.status === "Locked" && locked.last_ip ? (
                  <button
                    className="primary"
                    disabled={submitting}
                    onClick={async () => {
                      if (submitting || !locked.last_ip) return;
                      submit(true);
                      if (
                        await act({
                          type: "windows_sign_in",
                          grant: locked.grant,
                          address: locked.last_ip,
                        })
                      )
                        close();
                      submit(false);
                    }}
                  >
                    Open Remote Desktop
                  </button>
                ) : null}
              </div>
            </>
          ) : page.kind === "reconnect" ? (
            <form
              onSubmit={async (e) => {
                e.preventDefault();
                if (submitting) return;
                const ip = address.trim();
                if (
                  !/^\d{1,3}(\.\d{1,3}){3}$/.test(ip) ||
                  ip
                    .split(".")
                    .some((v) => Number(v) > 255 || String(Number(v)) !== v)
                ) {
                  fail("Enter the IPv4 address from My ID on the other PC.");
                  return;
                }
                submit(true);
                if (
                  await act({
                    type: "open",
                    grant: page.item.grant,
                    address: ip,
                  })
                )
                  close();
                submit(false);
              }}
            >
              <p>
                Connect to <b>{page.item.name}</b> at its last local address, or
                enter its current IP from <b>My ID</b>.
              </p>
              <label>
                Local IP
                <input
                  data-initial
                  autoComplete="off"
                  spellCheck={false}
                  maxLength={15}
                  value={address}
                  onChange={(e) => setAddress(e.target.value)}
                />
              </label>
              <p className="minor">
                Only this address will be contacted. The saved computer’s
                identity will be checked before connecting.
              </p>
              <div className="actions">
                <button type="button" onClick={close}>
                  Cancel
                </button>
                <button
                  className="primary"
                  disabled={submitting || !address.trim()}
                >
                  Connect
                </button>
              </div>
            </form>
          ) : page.kind === "edit" ? (
            <form
              onSubmit={async (e) => {
                e.preventDefault();
                if (await act({ type: "rename", grant: page.item.grant, name }))
                  close();
              }}
            >
              <label>
                Device name
                <input
                  data-initial
                  maxLength={64}
                  value={name}
                  onChange={(e) => rename(e.target.value)}
                />
              </label>
              <p>This name is visible only on this computer.</p>
              <div className="actions">
                <button type="button" onClick={close}>
                  Cancel
                </button>
                <button className="primary" disabled={!name.trim()}>
                  Save
                </button>
              </div>
            </form>
          ) : page.kind === "delete" || page.kind === "revoke" ? (
            <>
              <p className="prompt">
                {page.kind === "delete" ? "Remove " : "Stop allowing "}
                <b>{page.item.name}</b>
                {page.kind === "delete"
                  ? " and end its session?"
                  : " to control this computer?"}
              </p>
              <p>Connecting again will require fresh approval.</p>
              <div className="actions">
                <button
                  data-initial
                  onClick={() =>
                    page.kind === "revoke" ? open({ kind: "id" }) : close()
                  }
                >
                  {page.kind === "revoke" && <ArrowLeft />}Cancel
                </button>
                <button
                  className="destructive"
                  onClick={async () => {
                    if (
                      await act({
                        type: page.kind === "delete" ? "remove" : "revoke",
                        grant: page.item.grant,
                      })
                    )
                      close();
                  }}
                >
                  {page.kind === "delete" ? "Remove" : "Revoke"}
                </button>
              </div>
            </>
          ) : page.kind === "tray" ? (
            <>
              <p>
                Closing Devices keeps Local Connect in the system tray.
                Right-click its icon to open the app, pause incoming access or
                quit.
              </p>
              <div className="actions">
                <button onClick={close}>Cancel</button>
                <button
                  data-initial
                  className="primary"
                  onClick={async () => {
                    if (await act({ type: "minimize" })) close();
                  }}
                >
                  Got it
                </button>
              </div>
            </>
          ) : null}
          {error && (
            <p className="error" role="alert">
              {error}
            </p>
          )}
        </Modal>
      )}
    </main>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
