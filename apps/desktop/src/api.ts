import { invoke } from "@tauri-apps/api/core";
export type Device = {
  id: string;
  name: string;
  grant: string;
  status: string;
  hint: string;
  last_ip: string | null;
  nearby_ip: string | null;
};
export type Access = {
  id: string;
  name: string;
  grant: string;
  last: number | null;
};
export type Pair = {
  request: string;
  incoming: boolean;
  id: string;
  name: string;
  code: string;
  remaining_ms: number;
  step: "looking" | "verify" | "waiting";
};
export type Adapter = {
  index: number;
  ip: string;
  prefix: number;
  network: string;
  alias: string;
  kind: string;
  profile: string;
  automatic: boolean;
  rememberable: boolean;
  enabled: boolean;
  listening: boolean;
};
export type FoundPC = {
  id: string;
  ip: string;
  local_ip: string;
  name?: string | null;
  via: string;
};
export type NetworkDevice = {
  ip: string;
  local_ip: string;
  via: string;
  name: string | null;
  reachable: boolean;
  permanent: boolean;
};
export type Snapshot = {
  adapters: Adapter[];
  nearby: FoundPC[];
  network_devices: NetworkDevice[];
  automatic_discovery: boolean;
  remembered_lans: number;
  portable: boolean;
  revision: number;
  id: string;
  name: string;
  paused: boolean;
  startup: boolean;
  lan: boolean;
  outbound: boolean;
  explained: boolean;
  pair: Pair | null;
  devices: Device[];
  access: Access[];
  notice: string | null;
  retry_pairing: boolean;
  active: { grant: string; name: string; host: boolean; phase: string } | null;
  last_session: {
    host: boolean;
    format: string;
    seconds: number;
    frames: number;
    average: number;
    best_five: number | null;
    pointer_used: boolean;
    keyboard_used: boolean;
    sent_text: number;
    received_text: number;
    sent_files: number;
    received_files: number;
  } | null;
};
export type Invite = { size: number; modules: boolean[]; seconds: number };
export type Op =
  | {
      type:
        | "snapshot"
        | "invite"
        | "dismiss_invite"
        | "copy_id"
        | "forget_lans"
        | "dismiss"
        | "disconnect"
        | "cancel_transfer"
        | "quit"
        | "minimize";
    }
  | { type: "begin"; id: string; address: string }
  | { type: "copy_address"; ip: string }
  | { type: "firewall_hint"; ip: string }
  | {
      type: "find_pcs";
      index: number;
      ip: string;
      network: string;
      id?: string;
      direct?: string;
    }
  | {
      type: "network";
      index: number;
      ip: string;
      network: string;
      value: boolean;
    }
  | { type: "decide"; request: string; yes: boolean }
  | { type: "rename"; grant: string; name: string }
  | { type: "remove" | "revoke"; grant: string }
  | { type: "open"; grant: string; address?: string }
  | { type: "windows_sign_in"; grant: string; address: string }
  | { type: "pause" | "startup" | "automatic_discovery"; value: boolean };
export const send = <T = void>(op: Op) => invoke<T>("intent", { op });
export const readable = (id: string) => id.match(/.{1,4}/g)?.join("-") || id;
