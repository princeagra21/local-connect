#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use lc_core::Hub;
use lc_windows as win;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, State, WebviewWindow,
};

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Intent {
    Snapshot,
    Invite,
    DismissInvite,
    AutomaticDiscovery {
        value: bool,
    },
    ForgetLans,
    CopyId,
    FirewallHint {
        ip: std::net::Ipv4Addr,
    },
    CopyAddress {
        ip: std::net::Ipv4Addr,
    },
    FindPcs {
        index: u32,
        ip: std::net::Ipv4Addr,
        network: String,
        id: Option<String>,
        direct: Option<String>,
    },
    Begin {
        id: String,
        address: Option<String>,
    },
    Network {
        index: u32,
        ip: std::net::Ipv4Addr,
        network: String,
        value: bool,
    },
    Decide {
        request: String,
        yes: bool,
    },
    Rename {
        grant: String,
        name: String,
    },
    Remove {
        grant: String,
    },
    Revoke {
        grant: String,
    },
    Open {
        grant: String,
        address: Option<std::net::Ipv4Addr>,
    },
    WindowsSignIn {
        grant: String,
        address: std::net::Ipv4Addr,
    },
    Disconnect,
    Pause {
        value: bool,
    },
    Startup {
        value: bool,
    },
    CancelTransfer,
    Dismiss,
    Minimize,
    Quit,
}
type Check = CheckMenuItem<tauri::Wry>;
fn reveal(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        if let Some(hub) = app.try_state::<Arc<Hub>>() {
            hub.set_visible(true);
        }
        let _ = w.set_focus();
    }
}
fn quit(app: &AppHandle, hub: &Hub) {
    hub.quit();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(450)).await;
        app.exit(0);
    });
}
fn change(app: &AppHandle, hub: &Hub, op: Intent) -> anyhow::Result<Value> {
    use Intent::*;
    let v = match op {
        Snapshot => {
            let mut value = json!(hub.snapshot()?);
            value["portable"] = json!(app.config().identifier.ends_with(".portable"));
            value
        }
        Network {
            index,
            ip,
            network,
            value,
        } => json!(hub.set_network(index, ip, network, value)?),
        AutomaticDiscovery { value } => json!(hub.automatic_discovery(value)?),
        ForgetLans => json!(hub.forget_lans()?),
        Invite => json!(hub.invite()?),
        DismissInvite => json!(hub.dismiss_invite()),
        CopyId | CopyAddress { .. } => {
            anyhow::ensure!(!hub.hosting(), "Stop sharing first.");
            let snapshot = hub.snapshot()?;
            let id = snapshot.id;
            let mut text = format!("{}-{}-{}", &id[..4], &id[4..8], &id[8..]);
            if let CopyAddress { ip } = op {
                anyhow::ensure!(
                    snapshot.adapters.iter().any(|a| a.listening && a.ip == ip),
                    "Network changed. Check My ID again."
                );
                text.push_str(&format!("@{ip}"));
            }
            win::publish(win::sequence(), &win::Copied::Text(text))?;
            Value::Null
        }
        Decide { request, yes } => json!(hub.decide(&request, yes)?),
        Rename { grant, name } => json!(hub.rename(&grant, &name)?),
        Remove { grant } => json!(hub.remove(&grant)?),
        Revoke { grant } => json!(hub.revoke(&grant)?),
        Disconnect => json!(hub.disconnect()),
        Pause { value } => {
            hub.pause(value)?;
            app.state::<Check>().set_checked(hub.paused())?;
            json!(hub.paused())
        }
        Startup { value } => {
            anyhow::ensure!(
                !app.config().identifier.ends_with(".portable"),
                "Startup is unavailable in the portable test version."
            );
            hub.startup(value)?;
            json!(win::startup(None))
        }
        CancelTransfer => json!(hub.cancel_transfer()),
        Dismiss => json!(hub.dismiss()),
        Quit => json!(quit(app, hub)),
        Minimize => {
            hub.explain()?;
            if let Some(w) = app.get_webview_window("main") {
                w.hide()?;
                hub.set_visible(false);
            }
            Value::Null
        }
        Begin { .. }
        | Open { .. }
        | WindowsSignIn { .. }
        | FindPcs { .. }
        | FirewallHint { .. } => unreachable!(),
    };
    Ok(v)
}
#[tauri::command]
async fn intent(
    window: WebviewWindow,
    state: State<'_, Arc<Hub>>,
    op: Intent,
) -> Result<Value, String> {
    if window.label() != "main" {
        return Err("Local window required.".into());
    }
    let hub = state.inner();
    let result = match op {
        Intent::FirewallHint { ip } => {
            let hub = hub.clone();
            tokio::task::spawn_blocking(move || -> anyhow::Result<Value> {
                let (port,lookup,status) = hub.firewall_hint(ip)?;
                Ok(json!({"port":port,"lookup":lookup,"status":status,"path":std::env::current_exe()?.to_string_lossy()}))
            }).await.map_err(|_| "Could not read Windows rules.".to_string())?
        }
        Intent::FindPcs {
            index,
            ip,
            network,
            id,
            direct,
        } => hub
            .find_pcs(index, ip, &network, id.as_deref(), direct.as_deref())
            .await
            .map(|v| json!(v)),
        Intent::Begin { id, address } => hub.begin(&id, address.as_deref()).map(|d| json!(d)),
        Intent::Open { grant, address } => hub.open(&grant, address).map(|_| Value::Null),
        Intent::WindowsSignIn { grant, address } => hub
            .locked_target(&grant, address)
            .await
            .and_then(win::windows_sign_in)
            .map(|_| Value::Null),
        other => change(window.app_handle(), hub, other),
    };
    result.map_err(|e| e.to_string())
}
fn main() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| reveal(app)))
        .setup(|app| {
            let handle = app.handle().clone();
            let hub = Hub::load(
                app.path().app_local_data_dir()?,
                Box::new(move |topic, revision| {
                    let _ = handle.emit("changed", revision);
                    if topic == "incoming_request" {
                        reveal(&handle);
                    }
                }),
            )?;
            app.manage(hub.clone());
            let open = MenuItem::with_id(app, "open", "Open Local Connect", true, None::<&str>)?;
            let pause = CheckMenuItem::with_id(
                app,
                "pause",
                "Pause incoming access",
                true,
                hub.paused(),
                None::<&str>,
            )?;
            let exit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &pause, &exit_item])?;
            app.manage(pause);
            TrayIconBuilder::with_id("local-connect")
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("Local Connect")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    if matches!(
                        event,
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        }
                    ) {
                        reveal(tray.app_handle());
                    }
                })
                .on_menu_event(|app, event| {
                    let hub = app.state::<Arc<Hub>>();
                    match event.id().as_ref() {
                        "open" => reveal(app),
                        "pause" => {
                            let _ = hub.pause(!hub.paused());
                            let _ = app.state::<Check>().set_checked(hub.paused());
                        }
                        "quit" => quit(app, &hub),
                        _ => (),
                    }
                })
                .build(app)?;
            tauri::async_runtime::spawn(hub.run());
            if !std::env::args().any(|v| v == "--tray") {
                reveal(app.handle());
            }
            Ok(())
        })
        .on_window_event(|w, e| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = e {
                api.prevent_close();
                let hub = w.state::<Arc<Hub>>();
                hub.cancel_incoming_prompt();
                hub.dismiss_invite();
                if hub.explained() {
                    hub.set_visible(false);
                    let _ = w.emit("hiding", ());
                    let _ = w.hide();
                } else {
                    let _ = w.emit("tray_hint", ());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![intent])
        .run(tauri::generate_context!());
    if result.is_err() {
        win::alert("Local Connect could not start. Check WebView2 and sign in to the original Windows account. Access is disabled. Your existing identity has not been replaced.");
    }
}
