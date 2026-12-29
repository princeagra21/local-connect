import { useEffect, useRef, useState } from "react";
import {
  Check,
  ChevronRight,
  Copy,
  LoaderCircle,
  Search,
  Network,
  Monitor,
  Boxes,
  Laptop,
  Smartphone,
  Radar,
  ShieldCheck,
  ShieldAlert,
} from "lucide-react";
import {
  Adapter,
  FoundPC,
  NetworkDevice,
  Op,
  Snapshot,
  readable,
  send,
} from "./api";

export function ordered(list: Adapter[]) {
  // The Default Switch can be the lowest address even with Ethernet attached.
  return [...list].sort(
    (a, b) =>
      Number(a.kind === "Hyper-V") - Number(b.kind === "Hyper-V") ||
      Number(b.listening) - Number(a.listening) ||
      a.index - b.index,
  );
}
const keyFor = (a: Adapter) => [a.network, a.index, a.ip, a.prefix].join("/");
type Action = (op: Op) => Promise<boolean>;

const ruleMessages = {
  missing: "No inbound UDP rule found for this copy on this profile.",
  present:
    "UDP app rules found. Verify their scope if a PC still cannot connect.",
  block:
    "A block rule may apply to this copy. Ask your network admin to check it.",
  no_session: "Discovery has an app rule, but the session port has none.",
  no_lookup: "The session has an app rule, but the lookup port has none.",
  unknown: "Could not verify the Windows profile or app rules.",
};
type Hint = {
  path: string;
  status: keyof typeof ruleMessages;
  port: number;
  lookup: boolean;
};

export const networkAction = (a: Adapter) =>
  a.rememberable
    ? a.enabled
      ? "Forget LAN"
      : "Trust & remember"
    : a.enabled
      ? "Turn off"
      : "Use once";

// Public controllers can still see hosts without accepting inbound traffic.
// The only way to remember a network is a deliberate action on this computer.
export function LanSetup({
  s,
  act,
  details,
}: {
  s: Snapshot;
  act: Action;
  details: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [hint, setHint] = useState<Hint>();
  const physical = ordered(s.adapters).filter((a) => a.kind !== "Hyper-V");
  const a = physical[0] ?? ordered(s.adapters)[0];
  const checking =
    a?.listening && !s.active && !s.paused && !s.pair && a.kind !== "Hyper-V"
      ? keyFor(a)
      : "";
  const ip = a?.ip;
  useEffect(() => {
    setHint(undefined);
    if (!checking || !ip) return;
    let live = true;
    let timer = 0;
    const check = async (retry: boolean) => {
      try {
        const result = await send<Hint>({ type: "firewall_hint", ip });
        if (!live) return;
        setHint(result);
        if (retry && result.status === "missing")
          timer = window.setTimeout(() => void check(false), 12000);
      } catch {
        /* A stale profile will be replaced by the next snapshot. */
      }
    };
    const focus = () => {
      void check(false);
    };
    timer = window.setTimeout(() => void check(true), 1200);
    window.addEventListener("focus", focus);
    return () => {
      live = false;
      window.clearTimeout(timer);
      window.removeEventListener("focus", focus);
    };
  }, [checking, ip]);
  if (!a || s.active || s.paused || s.pair) return null;
  if (!a.enabled)
    return (
      <div className="lan-tip">
        <div className="tip-heading">
          <ShieldCheck /> Let other PCs find this PC
        </div>
        <p>
          {a.kind} · {a.ip} · {a.profile}
        </p>
        <p>
          {a.rememberable
            ? "Trust only a known LAN. This shares your PC name and allows pairing requests here after restart."
            : "Share this PC’s name and accept requests until you quit or change networks."}
        </p>
        <button
          className="secondary"
          disabled={busy}
          onClick={async () => {
            setBusy(true);
            await act({
              type: "network",
              index: a.index,
              ip: a.ip,
              network: a.network,
              value: true,
            });
            setBusy(false);
          }}
        >
          {networkAction(a)}
        </button>
      </div>
    );
  if (
    !hint ||
    !checking ||
    (hint.status === "present" && hint.lookup) ||
    hint.status === "unknown"
  )
    return null;
  return (
    <div className="lan-tip">
      <div className="tip-heading">
        <ShieldAlert /> Incoming connections may be blocked
      </div>
      <p>
        {!hint.lookup
          ? "Quit any other copies of Local Connect."
          : hint.status === "missing"
            ? "If Windows asks, allow this copy once on your trusted LAN. Keep it in the same folder."
            : ruleMessages[hint.status]}
      </p>
      <button className="text" onClick={details}>
        Network details
      </button>
    </div>
  );
}

export function NearbyList({
  pcs,
  pair,
  busy,
}: {
  pcs: FoundPC[];
  pair: (pc: FoundPC) => void;
  busy: boolean;
}) {
  return (
    <section className="nearby" aria-label="Nearby computers">
      <div className="group-title">
        <Radar /> Nearby <span>{pcs.length}</span>
      </div>
      {pcs.map((pc) => (
        <div className="row nearby-row" key={pc.id}>
          <span className="computer">
            <Monitor />
          </span>
          <div className="label">
            <div className="name">
              <span title={pc.name || pc.id}>{pc.name || readable(pc.id)}</span>
            </div>
            <small>
              {pc.via} · {pc.ip}
            </small>
            {pc.name && <small>{readable(pc.id)}</small>}
          </div>
          <button
            disabled={busy}
            className="secondary"
            aria-label={
              "Pair with " + (pc.name || readable(pc.id)) + " at " + pc.ip
            }
            onClick={() => pair(pc)}
          >
            Pair
          </button>
        </div>
      ))}
    </section>
  );
}

// Names are display hints. A device with an app reply is always shown in
// Nearby or Saved, independent of what its DNS name looks like.
function deviceGroup(d: NetworkDevice) {
  if (d.via === "Hyper-V") return "vm";
  const name = d.name ?? "";
  if (
    /desktop|laptop|notebook|workstation|windows|macbook|thinkpad|(?:^|[-_ ])pc(?:$|[-_ ])/i.test(
      name,
    )
  )
    return "pc";
  if (
    /^(?:android|iphone|ipad|oneplus|redmi|realme|galaxy|samsung|vivo|oppo|pixel|printer|smart-tv|chromecast)/i.test(
      name,
    )
  )
    return "other";
  return "pc";
}
function displayName(d: NetworkDevice) {
  return d.name ?? (d.via === "Hyper-V" ? "Virtual machine" : "Network device");
}

export function NetworkList({ s, busy }: { s: Snapshot; busy: boolean }) {
  const [pending, setPending] = useState("");
  const [message, setMessage] = useState<{ key: string; text: string }>();
  const devices = s.network_devices;
  const pcs = devices.filter((d) => deviceGroup(d) === "pc");
  const virtual = devices.filter((d) => deviceGroup(d) === "vm");
  const other = devices.filter((d) => deviceGroup(d) === "other");
  async function check(d: NetworkDevice, key: string) {
    const adapter = s.adapters.find((a) => a.ip === d.local_ip);
    if (!adapter || pending || busy) return;
    setPending(key);
    setMessage(undefined);
    try {
      const replies = await send<FoundPC[]>({
        type: "find_pcs",
        index: adapter.index,
        ip: adapter.ip,
        network: adapter.network,
        direct: d.ip,
      });
      setMessage({
        key,
        text: replies.length
          ? "Local Connect replied. Look in Nearby or Saved."
          : "No reply. Open Local Connect on that PC and check My ID → Listening.",
      });
    } catch (e) {
      setMessage({ key, text: String(e) });
    } finally {
      setPending("");
    }
  }
  function row(d: NetworkDevice) {
    const key = [d.local_ip, d.ip].join("/");
    const Icon =
      d.via === "Hyper-V"
        ? Boxes
        : deviceGroup(d) === "other"
          ? Smartphone
          : /laptop|notebook|thinkpad/i.test(d.name ?? "")
            ? Laptop
            : Monitor;
    return (
      <div key={key} className="network-item">
        <div className="row network-row">
          <span className="computer">
            <Icon />
          </span>
          <div className="label">
            <div className="name">
              <span title={displayName(d)}>{displayName(d)}</span>
            </div>
            <small>
              {d.ip} · {d.via}
            </small>
          </div>
          <button
            type="button"
            className="text"
            disabled={busy || !!pending}
            aria-label={"Check Local Connect on " + d.ip}
            title="Check for Local Connect on this address"
            onClick={() => void check(d, key)}
          >
            {pending === key ? <LoaderCircle className="spin" /> : "Check"}
          </button>
        </div>
        {message?.key === key && (
          <p className="network-result" role="status">
            {message.text}
          </p>
        )}
      </div>
    );
  }
  return (
    <section className="network-list" aria-label="Windows network devices">
      <div className="group-title">
        <Network /> On your network <span>{devices.length}</span>
      </div>
      <p className="network-intro">
        Windows found these devices. Open Local Connect on the other PC to pair.
      </p>
      {pcs.map(row)}
      {!!virtual.length && (
        <div className="group-title">
          <Boxes /> Hyper-V <span>{virtual.length}</span>
        </div>
      )}
      {virtual.map(row)}
      {!!other.length && (
        <details>
          <summary>Other devices ({other.length})</summary>
          {other.map(row)}
        </details>
      )}
    </section>
  );
}

function Firewall({
  adapter: a,
  disabled,
}: {
  adapter: Adapter;
  disabled: boolean;
}) {
  const [hint, setHint] = useState<Hint>();
  const [error, setError] = useState("");
  const [checking, setChecking] = useState(false);
  return (
    <>
      <button
        className="text check-rule"
        type="button"
        aria-label={"Check firewall on " + a.kind + " " + a.ip}
        disabled={checking || disabled}
        onClick={async () => {
          setChecking(true);
          setError("");
          try {
            setHint(await send<Hint>({ type: "firewall_hint", ip: a.ip }));
          } catch (e) {
            setError(String(e));
          } finally {
            setChecking(false);
          }
        }}
      >
        {checking ? "Checking…" : "Check firewall"}
      </button>
      {error && <p role="alert">{error}</p>}
      {hint && (
        <div className="firewall" role="status">
          <b>{ruleMessages[hint.status]}</b>
          <p>
            UDP {hint.port} for the session and 47182 for discovery. Ask IT to
            check this file on the trusted subnet.
          </p>
          {a.listening && !hint.lookup && (
            <p className="attention">
              UDP 47182 is unavailable. Quit other copies of Local Connect and
              reopen this one.
            </p>
          )}
          <code>{hint.path}</code>
          <p>Read-only check. Other rules may apply.</p>
        </div>
      )}
    </>
  );
}

export function Receive({ s, act }: { s: Snapshot; act: Action }) {
  const [copied, mark] = useState("");
  const [pending, setPending] = useState("");
  const adapters = ordered(s.adapters);
  if (!adapters.length) return <p>No LAN detected. Check Ethernet or Wi-Fi.</p>;
  return (
    <section className="receive" aria-label="Receive requests">
      {s.paused && (
        <p className="error">Incoming access is paused in Settings.</p>
      )}
      {adapters.some((a) => !a.enabled) && (
        <p>
          Enable only a trusted LAN to share your PC name and accept requests.
          You can forget it in Settings.
        </p>
      )}
      {adapters.map((a) => (
        <div key={keyFor(a)} className="lan-row">
          <div className="lan-description">
            <b>{a.kind}</b> <small>· {a.profile}</small>
            <div className="ip">
              {a.ip}/{a.prefix}
            </div>
            <small className={a.listening && !s.paused ? "ready" : "attention"}>
              {a.listening
                ? s.paused
                  ? "Paused"
                  : "Listening"
                : a.enabled
                  ? "Starting or unavailable"
                  : "Incoming off"}
            </small>
          </div>
          {a.listening ? (
            <button
              type="button"
              className="secondary"
              disabled={s.paused}
              aria-label={"Copy ID and IP for " + a.kind + " " + a.ip}
              onClick={async () => {
                if (await act({ type: "copy_address", ip: a.ip })) {
                  mark(a.ip);
                  window.setTimeout(() => mark(""), 2300);
                }
              }}
            >
              {copied === a.ip ? (
                <>
                  <Check />
                  Copied
                </>
              ) : (
                <>
                  <Copy />
                  ID + IP
                </>
              )}
            </button>
          ) : (
            !a.enabled && (
              <button
                type="button"
                className="primary"
                disabled={!!s.active || !!pending}
                onClick={async () => {
                  setPending(a.ip);
                  await act({
                    type: "network",
                    index: a.index,
                    ip: a.ip,
                    network: a.network,
                    value: true,
                  });
                  setPending("");
                }}
              >
                {networkAction(a)}
              </button>
            )
          )}
          <Firewall
            key={String(a.listening)}
            adapter={a}
            disabled={!!s.active}
          />
        </div>
      ))}
    </section>
  );
}

export function AddComputer({
  s,
  id,
  address,
  enter,
  setAddress,
  done,
  fail,
  close,
}: {
  s: Snapshot;
  id: string;
  address: string;
  enter: (s: string) => void;
  setAddress: (s: string) => void;
  done: (grant: string | null) => Promise<void>;
  fail: (s: string) => void;
  close: () => void;
}) {
  const [choice, choose] = useState("");
  const [results, show] = useState<{
    key: string;
    pcs: FoundPC[];
    direct?: string;
    typed?: string;
  }>();
  const [busy, wait] = useState<"find" | "begin" | null>(null);
  const active = useRef(true);
  useEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
    };
  }, []);
  const list = ordered(s.adapters);
  const nic = list.find((a) => keyFor(a) === choice) ?? list[0];
  const key = nic ? keyFor(nic) : "";
  const selected = useRef(key);
  selected.current = key;
  const autoAddress = useRef(false);
  const current = results?.key === key ? results : undefined;
  const justIp = !id.trim() && !!address.trim();
  const candidates =
    !nic || id.trim() || address.trim() || current?.direct || current?.typed
      ? []
      : s.network_devices.filter(
          (d) => d.local_ip === nic.ip && deviceGroup(d) !== "other",
        );
  // The parent keeps receiving presence events while the dialog is open.
  // Keep a direct test separate so a failed unicast cannot look successful.
  const live =
    !nic || current?.direct || (!current && (id.trim() || address.trim()))
      ? []
      : s.nearby.filter(
          (p) =>
            p.local_ip === nic.ip &&
            (!current?.typed || p.id === current.typed),
        );
  const pcs =
    current || live.length
      ? [
          ...live,
          ...(current?.pcs ?? []).filter(
            (p) => !live.some((row) => row.id === p.id),
          ),
        ]
      : undefined;
  useEffect(() => {
    if (!results?.pcs.length) return;
    const timer = window.setTimeout(() => show(undefined), 25000);
    return () => window.clearTimeout(timer);
  }, [results]);
  function usePeer(p: FoundPC) {
    enter(readable(p.id));
    autoAddress.current = true;
    setAddress(p.ip);
    fail("");
    show(undefined);
  }
  function search(typed?: string, direct?: string) {
    if (!nic) throw Error("Connect to a local network first.");
    return send<FoundPC[]>({
      type: "find_pcs",
      index: nic.index,
      ip: nic.ip,
      network: nic.network,
      id: typed,
      direct,
    });
  }
  async function find(direct?: string) {
    if (busy) return;
    fail("");
    wait("find");
    show(undefined);
    try {
      const pcs = await search(undefined, direct);
      if (active.current && selected.current === key)
        show({ key, pcs, direct });
    } catch (e) {
      if (active.current) fail(String(e));
    } finally {
      if (active.current) wait(null);
    }
  }
  return (
    <form
      onSubmit={async (e) => {
        e.preventDefault();
        if (busy) return;
        if (justIp) return find(address.trim());
        if (!id.trim()) return;
        wait("begin");
        fail("");
        try {
          let target = address.trim();
          if (!target) {
            const matches = await search(id);
            if (!active.current) return;
            if (selected.current !== key)
              throw Error("Network changed. Check the selected LAN.");
            if (matches.length !== 1) {
              show({
                key,
                pcs: matches,
                typed: id.replace(/[ -]/g, "").toUpperCase(),
              });
              return;
            }
            target = matches[0].ip;
            autoAddress.current = true;
            setAddress(target);
          }
          const existing = await send<string | null>({
            type: "begin",
            id,
            address: target,
          });
          if (active.current) await done(existing);
        } catch (e) {
          if (active.current) fail(String(e));
        } finally {
          if (active.current) wait(null);
        }
      }}
    >
      <section className="lan-search" aria-label="Find Local Connect PCs">
        <div className="search-title">
          <Network /> Search this LAN
        </div>
        <div className="lan-choose">
          <select
            aria-label="Search network"
            value={key}
            disabled={!!busy || !nic}
            onChange={(e) => {
              choose(e.target.value);
              show(undefined);
              autoAddress.current = false;
              setAddress("");
              fail("");
            }}
          >
            {list.map((a) => (
              <option key={keyFor(a)} value={keyFor(a)}>
                {a.kind} · {a.ip}/{a.prefix}
              </option>
            ))}
            {!nic && <option value="">No local network</option>}
          </select>
          <button
            type="button"
            className="secondary"
            disabled={!!busy || !nic}
            onClick={() => void find()}
          >
            {busy === "find" ? <LoaderCircle className="spin" /> : <Search />}
            Find PCs
          </button>
        </div>
        <div aria-live="polite" className="minor">
          {busy ? (
            "Checking the connection…"
          ) : pcs?.length === 0 ? (
            current?.direct ? (
              "No Local Connect reply from " +
              current.direct +
              ". Check Wi-Fi → Listening on that PC, its firewall and guest Wi-Fi isolation."
            ) : (
              <>
                No matching reply. Open <b>Local Connect</b> on the other PC
                too. In <b>My ID</b>, check that its Wi-Fi or Ethernet says{" "}
                <b>Listening</b>.{" "}
                {s.automatic_discovery && "This list updates automatically."}
              </>
            )
          ) : pcs?.length ? (
            current?.direct ? (
              "Direct reply received. Select the matching ID below, then continue to compare codes."
            ) : (
              "Select the ID shown on the other PC. Compare the code on both screens before approval."
            )
          ) : nic?.listening ? (
            "Open Local Connect on both PCs. Ethernet and Wi-Fi can work together."
          ) : (
            "Open Local Connect on the other PC. Incoming access stays off here."
          )}
        </div>
        {!!pcs?.length && (
          <div className="found-list">
            {pcs.map((p) => (
              <button
                key={p.id + p.ip}
                type="button"
                disabled={!!busy}
                onClick={() => usePeer(p)}
              >
                <span>
                  <b>{p.name || readable(p.id)}</b>
                  <small>
                    {p.name && readable(p.id) + " · "}
                    {p.ip}
                  </small>
                </span>
                <ChevronRight />
              </button>
            ))}
          </div>
        )}
        {candidates.some((d) => !pcs?.some((p) => p.ip === d.ip)) && (
          <div className="found-list">
            <small>Seen by Windows · Select to check Local Connect</small>
            {candidates
              .filter((d) => !pcs?.some((p) => p.ip === d.ip))
              .map((d) => (
                <button
                  type="button"
                  key={d.ip}
                  disabled={!!busy}
                  aria-label={"Find Local Connect at " + d.ip}
                  onClick={() => {
                    setAddress(d.ip);
                    void find(d.ip);
                  }}
                >
                  <span>
                    <b>{displayName(d)}</b>
                    <small>{d.ip}</small>
                  </span>
                  <Search />
                </button>
              ))}
          </div>
        )}
      </section>
      <p>
        Or paste the other PC’s <b>ID</b> or <b>ID + IP</b> from My ID.
      </p>
      <label>
        Device ID
        <input
          data-initial
          autoComplete="off"
          maxLength={80}
          className="entry"
          value={id}
          disabled={!!busy}
          onChange={(e) => {
            const raw = e.target.value;
            const both = /^([a-zA-Z0-9 -]+)@([0-9.]{7,15})$/.exec(raw.trim());
            if (both) {
              enter(both[1].trim());
              autoAddress.current = true;
              setAddress(both[2]);
            } else {
              if (autoAddress.current) setAddress("");
              autoAddress.current = false;
              enter(raw);
            }
            show(undefined);
            fail("");
          }}
          placeholder="7K3M-9P2D-R6TW"
          spellCheck={false}
        />
      </label>
      <label>
        Local IP (optional)
        <input
          autoComplete="off"
          spellCheck={false}
          maxLength={15}
          disabled={!!busy}
          value={address}
          onChange={(e) => {
            autoAddress.current = false;
            setAddress(e.target.value);
            show(undefined);
            fail("");
          }}
          placeholder="192.168.1.24"
        />
      </label>
      <p className="minor">
        {justIp
          ? "Checks this IP only. No pairing request is sent."
          : "Or leave Device ID blank and enter the other PC’s IPv4 address to find it directly."}
      </p>
      <div className="actions">
        <button type="button" onClick={close}>
          Cancel
        </button>
        <button
          className="primary"
          disabled={(!id.trim() && !justIp) || !!busy || !nic}
        >
          {justIp ? "Find by IP" : "Continue"}
        </button>
      </div>
    </form>
  );
}
