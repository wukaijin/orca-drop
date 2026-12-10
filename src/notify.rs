use crate::share::log_line;

/// Show a lightweight native Windows Toast notification after successful delivery.
/// Failures (for example when running unpackaged in `--preview-ui`) are logged and
/// ignored so they never block process exit.
#[cfg(windows)]
pub fn show_delivery_toast(target_label: &str) {
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

    let title = "Orca Drop";
    let body = format!("已送入 Orca（{}）", target_label);
    let xml = format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        xml_escape(title),
        xml_escape(&body)
    );

    let result: windows::core::Result<()> = (|| {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        // Try packaged default notifier first, then fall back to explicit Sparse Package AUMID.
        let notifier = ToastNotificationManager::CreateToastNotifier().or_else(|_| {
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from("OrcaDrop!OrcaDrop"))
        })?;
        notifier.Show(&toast)?;
        Ok(())
    })();

    if let Err(err) = result {
        log_line(&format!("toast notification skipped: {}", err));
    }
}

#[cfg(not(windows))]
pub fn show_delivery_toast(_target_label: &str) {}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::xml_escape;

    #[test]
    fn escapes_xml_special_characters() {
        assert_eq!(
            xml_escape("Lucid <Home> & \"Item\" '3'"),
            "Lucid &lt;Home&gt; &amp; &quot;Item&quot; &apos;3&apos;"
        );
    }
}
