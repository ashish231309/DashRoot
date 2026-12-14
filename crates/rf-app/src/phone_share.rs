//! Browser-based phone sharing over a temporary, self-signed HTTPS session.
//!
//! DashRoot peers continue to use the existing nearby protocol. This browser endpoint is a
//! deliberate QR-initiated guest session and never advertises or exposes files to the internet.

use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::settings_view;
use crate::t;
use crate::theme::Palette;

#[derive(Default)]
struct ShareState {
    active: Option<ActiveShare>,
    error: Option<String>,
}

struct ActiveShare {
    server: rf_nearby::web::WebShare,
    qr: Vec<Vec<bool>>,
}

impl Global for ShareState {}

/// Starts a temporary phone link for selected files (or just a receive link when `paths` is empty).
pub(crate) fn start(paths: Vec<PathBuf>, cx: &mut App) {
    if paths.iter().any(|p| !p.is_file()) {
        set_error(t!("Telefon paylaşımı şu anda klasörleri değil, seçilen dosyaları destekliyor.").into(), cx);
        return;
    }
    if cx.try_global::<ShareState>().is_none() {
        cx.set_global(ShareState::default());
    }
    {
        let state = cx.global_mut::<ShareState>();
        state.active = None;
        state.error = None;
    }
    let inbox = crate::ferry::inbox_of(cx.global::<crate::settings::Settings>());
    let work = cx.background_executor().spawn(async move {
        let snapshot = rf_win::sysstatus::network::read_once();
        let ip: IpAddr = snapshot.address.ok_or_else(|| anyhow::anyhow!("No local Wi-Fi or Ethernet address is available."))?.parse()?;
        anyhow::ensure!(is_private_lan(ip), "Phone sharing is limited to private local-network IPv4 addresses.");
        let server = rf_nearby::web::WebShare::start(ip, paths, inbox)?;
        let qr = crate::qr::encode(&server.url).ok_or_else(|| anyhow::anyhow!("Could not create a QR code for this network address."))?;
        Ok::<_, anyhow::Error>((server, qr))
    });
    cx.spawn(async move |cx| {
        let result = work.await;
        let expires_for = result.as_ref().ok().map(|(server, _)| server.url.clone());
        let _ = cx.update(|cx| {
            if cx.try_global::<ShareState>().is_none() {
                cx.set_global(ShareState::default());
            }
            match result {
                Ok((server, qr)) => cx.global_mut::<ShareState>().active = Some(ActiveShare { server, qr }),
                Err(error) => {
                    log::warn!("phone share could not start: {error:#}");
                    cx.global_mut::<ShareState>().error = Some(error.to_string());
                }
            }
            settings_view::open_page(settings_view::Page::Ferry, cx);
            crate::workspace::show_settings(cx);
            cx.refresh_windows();
        });
        if let Some(url) = expires_for {
            cx.spawn(async move |cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(10 * 60)).await;
                let _ = cx.update(|cx| {
                    let is_same = cx.try_global::<ShareState>().and_then(|s| s.active.as_ref()).is_some_and(|a| a.server.url == url);
                    if is_same {
                        cx.global_mut::<ShareState>().active = None;
                        cx.refresh_windows();
                    }
                });
            }).detach();
        }
    }).detach();
}

fn is_private_lan(ip: IpAddr) -> bool {
    let IpAddr::V4(ip) = ip else { return false };
    let [a, b, _, _] = ip.octets();
    !ip.is_loopback() && (ip.is_private() || (a == 169 && b == 254) || (a == 100 && (64..=127).contains(&b)))
}

fn set_error(error: String, cx: &mut App) {
    if cx.try_global::<ShareState>().is_none() {
        cx.set_global(ShareState::default());
    }
    cx.global_mut::<ShareState>().error = Some(error);
    settings_view::open_page(settings_view::Page::Ferry, cx);
    crate::workspace::show_settings(cx);
    cx.refresh_windows();
}

pub(crate) fn stop(cx: &mut App) {
    if cx.try_global::<ShareState>().is_some() {
        let state = cx.global_mut::<ShareState>();
        state.active = None;
        state.error = None;
    }
    cx.refresh_windows();
}

/// Settings content for phone transfers. The certificate warning is intentionally immediately below the QR.
pub(crate) fn settings_cards(p: &Palette, cx: &mut App) -> Vec<AnyElement> {
    let mut cards = Vec::new();
    if let Some(state) = cx.try_global::<ShareState>() {
        if let Some(active) = &state.active {
            let url = active.server.url.clone();
            let fingerprint = active.server.certificate_fingerprint.clone();
            let qr = qr_image(&active.qr);
            let copy_url = url.clone();
            let body = v_flex()
                .w_full()
                .items_center()
                .gap_3()
                .p_4()
                .child(div().w_full().text_sm().font_weight(FontWeight::SEMIBOLD).child(t!("Bağlanmak için QR kodunu okutun")))
                .child(gpui_kit::img(qr).size(px(244.)).object_fit(ObjectFit::Contain))
                .child(
                    div()
                        .w_full()
                        .text_xs()
                        .text_color(p.text_secondary)
                        .whitespace_normal()
                        .child(t!("Android, bu geçici HTTPS sertifikası yerel olarak oluşturulduğu için bir sertifika uyarısı gösterebilir. Devam etmeden önce burada gösterilen adresi açtığınızı doğrulayın.")),
                )
                .child(
                    div().w_full().text_xs().text_color(p.text_tertiary).child(t!("Bu bağlantı 10 dakika sonra sona erer.")),
                )
                .child(gpui_kit::component::text::TextView::markdown("phone-share-url", format!("`{url}`")).selectable(true).into_any_element())
                .child(div().w_full().text_xs().text_color(p.text_tertiary).child(format!("{}: {fingerprint}", t!("Sertifika SHA-256"))))
                .child(
                    h_flex()
                        .gap_2()
                        .child(settings_view::button("phone-share-copy", p, t!("Bağlantıyı kopyala"), move |_, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_url.clone()));
                        }))
                        .child(settings_view::button("phone-share-stop", p, t!("Paylaşımı durdur"), |_, cx| stop(cx))),
                );
            cards.push(settings_view::shell(p).child(body).into_any_element());
        } else {
            cards.push(start_card(p));
            if let Some(error) = &state.error {
                cards.push(settings_view::card(p, gpui_kit::assets::IconName::TriangleAlert, t!("Telefon paylaşımı başlatılamadı"), Some(error), div().into_any_element()));
            }
        }
    } else {
        cards.push(start_card(p));
    }
    cards.push(receive_folder_card(p, cx));
    cards
}

fn start_card(p: &Palette) -> AnyElement {
    settings_view::card(
        p,
        gpui_kit::assets::IconName::Send,
        t!("Telefonla gönder veya al"),
        Some(t!("Geçici bir yerel bağlantı başlatın. Seçilen dosyaları indirmek veya telefondan dosya yüklemek için telefon kamerasıyla QR kodunu okutun. Aktarım sırasında tarayıcı açık kalmalıdır.")),
        settings_view::button("phone-share-start", p, t!("Telefon QR kodunu göster"), |_, cx| start(Vec::new(), cx)),
    )
}

fn receive_folder_card(p: &Palette, cx: &mut App) -> AnyElement {
    let settings = cx.global::<crate::settings::Settings>();
    let inbox = crate::ferry::inbox_of(settings).to_string_lossy().into_owned();
    let custom = !settings.ferry_inbox.trim().is_empty();
    settings_view::card(
        p,
        gpui_kit::assets::IconName::FolderDown,
        t!("Gelen dosyalar"),
        Some(inbox.as_str()),
        h_flex()
            .gap_2()
            .children(custom.then(|| settings_view::button("phone-inbox-reset", p, t!("Varsayılan"), |_, cx| {
                crate::settings::update(cx, |s| s.ferry_inbox.clear());
            })))
            .child(settings_view::button("phone-inbox", p, t!("Değiştir…"), |_, cx| {
                let (tx, rx) = futures::channel::oneshot::channel::<Option<PathBuf>>();
                let title = t!("Gelen dosyaların klasörünü seçin");
                rf_win::sta::run(move |owner| {
                    let _ = tx.send(rf_win::dialogs::pick(owner, title, rf_win::dialogs::Pick::Folder));
                });
                cx.spawn(async move |cx| {
                    if let Ok(Some(path)) = rx.await {
                        let _ = cx.update(|cx| crate::settings::update(cx, |s| s.ferry_inbox = path.to_string_lossy().into_owned()));
                    }
                }).detach();
            }))
            .into_any_element(),
    )
}

fn qr_image(matrix: &[Vec<bool>]) -> Arc<RenderImage> {
    const SCALE: u32 = 4;
    const QUIET: usize = 4;
    let side = ((matrix.len() + QUIET * 2) as u32) * SCALE;
    let pixels = image::RgbaImage::from_fn(side, side, |x, y| {
        let mx = (x / SCALE) as usize;
        let my = (y / SCALE) as usize;
        let dark = mx >= QUIET && my >= QUIET && mx < QUIET + matrix.len() && my < QUIET + matrix.len() && matrix[my - QUIET][mx - QUIET];
        if dark { image::Rgba([0, 0, 0, 255]) } else { image::Rgba([255, 255, 255, 255]) }
    });
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}

#[cfg(test)]
mod tests {
    use super::is_private_lan;
    use std::net::IpAddr;

    #[test]
    fn phone_share_only_binds_to_lan_addresses() {
        for ip in ["10.0.0.4", "172.16.0.4", "192.168.1.4", "169.254.1.2", "100.64.0.4"] {
            assert!(is_private_lan(ip.parse::<IpAddr>().unwrap()));
        }
        for ip in ["127.0.0.1", "8.8.8.8", "1.1.1.1"] {
            assert!(!is_private_lan(ip.parse::<IpAddr>().unwrap()));
        }
    }
}
