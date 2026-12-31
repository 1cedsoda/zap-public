//! What a page of a maker's site links, and which of it is worth a request.

use url::Url;

macro_rules! re {
    ($s:expr) => {{
        static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        RE.get_or_init(|| regex::Regex::new($s).expect("valid regex"))
    }};
}
pub(super) use re;

/// The text of a page in the charset it names. Japanese and Chinese sites are often older than UTF-8.
pub fn decode(headers: &[(String, String)], body: &[u8]) -> String {
    let head = String::from_utf8_lossy(&body[..body.len().min(2048)]).to_lowercase();
    let named = headers
        .iter()
        .filter(|(k, _)| k == "content-type")
        .map(|(_, v)| v.to_lowercase())
        .chain([head])
        .find_map(|t| {
            re!(r#"charset\s*=\s*["']?([a-z0-9_-]+)"#)
                .captures(&t)
                .map(|c| c[1].to_owned())
        });
    let enc = named
        .and_then(|n| encoding_rs::Encoding::for_label(n.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    enc.decode(body).0.into_owned()
}

fn plain(html: &str) -> String {
    let t = re!(r"(?s)<[^>]*>").replace_all(html, " ");
    let t = t
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&quot;", "\"");
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    t.chars().take(120).collect()
}

/// Every link of a page as (address, text). Addresses in scripts count too, when they name a PDF.
pub fn links(html: &str, base: &str) -> Vec<(String, String)> {
    let Ok(base) = Url::parse(base) else {
        return Vec::new();
    };
    let base = re!(r#"(?i)<base\s[^>]*href\s*=\s*["']([^"']+)"#)
        .captures(html)
        .and_then(|c| base.join(&c[1]).ok())
        .unwrap_or(base);
    let mut out: Vec<(String, String)> = Vec::new();
    let mut add = |to: &str, text: String| {
        let to = to
            .trim()
            .replace("&amp;", "&")
            .replace("\\u002F", "/")
            .replace("\\/", "/");
        if to.is_empty() || to.starts_with('#') || to.contains("${") || to.contains("{{") {
            return;
        }
        if let Ok(mut u) = base.join(&to)
            && matches!(u.scheme(), "http" | "https")
        {
            u.set_fragment(None);
            let u = u.to_string();
            if u.len() < 600 && !out.iter().any(|(x, _)| *x == u) {
                out.push((u, text));
            }
        }
    };
    let anchor =
        re!(r#"(?is)<a\b([^>]*?)\bhref\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>"']+))([^>]*)>(.{0,1500}?)</a>"#);
    for c in anchor.captures_iter(html).take(4000) {
        let to = [2, 3, 4]
            .iter()
            .find_map(|i| c.get(*i))
            .map_or("", |m| m.as_str());
        let mut text = plain(&c[6]);
        for attributes in [&c[1], &c[5]] {
            if let Some(t) = re!(r#"(?i)\b(?:title|download)\s*=\s*["']([^"']{2,100})"#).captures(attributes)
            {
                text = format!("{text} {}", &t[1]);
            }
        }
        add(to, text.trim().to_owned());
    }
    for c in re!(r#"(?i)["'(>=]\s*([^"'()<>\s]{4,400}?\.pdf(?:\?[^"'()<>\s]*)?)["')<]"#)
        .captures_iter(html)
        .take(4000)
    {
        add(&c[1], String::new());
    }
    out
}

/// A reservation in the head of a page, as TDMRep and the `noai` tag write it.
pub fn reserves(html: &str) -> bool {
    re!(r#"(?i)<meta\b[^>]*name\s*=\s*["'](tdm-reservation|robots)["'][^>]*>"#)
        .captures_iter(html)
        .any(|c| {
            let tag = c[0].to_lowercase();
            if &c[1].to_lowercase() == "robots" {
                re!(r"\bno(?:ai|imageai|ml)\b").is_match(&tag)
            } else {
                re!(r#"content\s*=\s*["']?\s*1"#).is_match(&tag)
            }
        })
}
/// The addresses of a sitemap, and whether it is an index of further ones.
pub fn sitemap(xml: &str) -> (Vec<String>, bool) {
    let list = re!(r"(?is)<loc>\s*(?:<!\[CDATA\[)?\s*(\S+?)\s*(?:\]\]>)?\s*</loc>")
        .captures_iter(xml)
        .take(50_000)
        .map(|c| c[1].replace("&amp;", "&"))
        .collect();
    (list, xml.contains("<sitemapindex"))
}

pub fn names_pdf(url: &str) -> bool {
    url.split(['?', '#'])
        .next()
        .is_some_and(|p| p.to_lowercase().ends_with(".pdf"))
        || re!(r"(?i)\.pdf(?:$|[&?#/])").is_match(url)
}

/// The words of an address, percent signs resolved.
fn words(url: &str, text: &str) -> String {
    let path = crate::net::path(url);
    let path: String = url::form_urlencoded::parse(path.replace('+', "%2B").as_bytes())
        .map(|(k, v)| format!("{k}={v} "))
        .collect();
    format!("{path} {text}")
        .to_lowercase()
        .replace(['_', '-', '%'], " ")
}

/// What else makers publish as PDF, by name.
pub fn other_paper(low: &str) -> bool {
    re!(concat!(
        r"catalog|katalog|brochure|broschüre|flyer|prospekt|certificat|zertifikat|\bcerts?\b|\biso ?\d{4,}|\brohs|\breach\b|msds|\bsds\b",
        r"|user ?guide|manual|handbuch|anleitung|application ?note|\bapp ?note|\ban ?\d{3,}|white ?paper|declaration|konformit|conformity",
        r"|policy|presentation|roadmap|terms|conflict|warranty|annual|financial|report|newsletter|press|selection|selector|overview|guide\b",
        r"|errata|\bpcn\b|end of life|\beol\b|quick ?start|code of conduct|\bagb\b|datenschutz|supplier|environment|sustainab|csr\b",
        r"|meeting|minutes|\besg\b|quarter|\bq[1-4]\b|\b20\d\dq[1-4]|financ|shareholder|disclaimer|ethics|training|licen[cs]e|article|privacy|faq\b",
        r"|決算|財報|财报|股東|股东|法說|議事|プライバシー|お知らせ|説明会|年报|年報",
        r"|\bul ?\d{4,}|\bvde\b|\btuv\b|\bcqc\b|\bce ?(?:cert|decl)|test ?report|packing|packaging|tape and reel|profile|company",
        r"|证书|认证|目录|选型|手冊|用户手册|应用笔记|报告|宣传|公司|声明|カタログ|証明|ガイド|マニュアル|報告|方針|アプリケーションノート"
    ))
    .is_match(low)
}

/// How likely a PDF link is a datasheet: 0 is unknown, below it is some other paper.
pub fn paper_score(url: &str, text: &str) -> i32 {
    let low = words(url, text);
    let mut s = 0;
    if re!(r"data ?sheet|datenblatt|数据手册|规格书|規格書|データシート|仕様書|承认书|承認書").is_match(&low)
    {
        s += 3;
    }
    if re!(r"\bspec|\bds ?\d*\b|drawing|zeichnung|产品资料|外形図|图纸|\blit/").is_match(&low) {
        s += 1;
    }
    if other_paper(&low) {
        s -= 4;
    }
    s
}

/// A link that is no `.pdf` by name but reads as a download.
pub fn may_be_paper(url: &str, text: &str) -> bool {
    let low = words(url, text);
    re!(r"data ?sheet|datenblatt|规格书|規格書|数据手册|データシート|\bpdf\b|getfile|download\.(?:php|asp)|file ?id|/lit/|仕様書").is_match(&low)
        && !skipped(url)
}

/// Addresses that lead to no document or that change state.
pub fn skipped(url: &str) -> bool {
    let low = url.to_lowercase();
    let path = low.split('?').next().unwrap_or(&low);
    re!(concat!(
        r"\.(?:jpe?g|png|gif|svg|webp|ico|css|js|json|zip|rar|7z|gz|exe|msi|dmg|stp|step|igs|iges|dxf|dwg|stl|lib|mod|cir|ibs",
        r"|mp4|mov|avi|mp3|wav|docx?|xlsx?|pptx?|csv|txt|xml|rss|woff2?|ttf|eot|apk|bin|hex|bxl|sldprt)$"
    ))
    .is_match(path)
        || re!(
            r"(?:/|\b)(?:log(?:in|out|on)|sign(?:in|up)|register|cart|basket|checkout|wishlist|compare|account|password|unsubscribe|wp-admin|add-to|mailto|print=|share=|replytocom)"
        )
        .is_match(&low)
}

/// How likely a page leads to datasheets.
pub fn page_score(url: &str, text: &str) -> i32 {
    let low = words(url, text);
    let mut s = 0;
    if re!(concat!(
        r"product|produkt|datasheet|data sheet|datenbl|download|document|series|serie|categor|parts?\b|component|bauteil|spec|technical|catalog",
        r"|resistor|capacitor|inductor|connector|relay|switch|sensor|diode|mosfet|transistor|module|memory|crystal|oscillator|led\b|mcu|fpga",
        r"|spacer|stand.?off|insert|fastener|screw|heat.?sink|shield|enclosure|gehäuse|kühlkörper|holder|fuse|batter|motor|\bfans?\b|buzzer|speaker|microphone|processor|dram",
        r"|产品|規格|规格|下载|资料|型号|製品|データ|ダウンロード|シリーズ|品种"
    ))
    .is_match(&low)
    {
        s += 3;
    }
    if re!(concat!(
        r"news|career|job|about|contact|privacy|cookie|blog|event|press|investor|\bcsr\b|legal|terms|video|forum|imprint|impressum|datenschutz",
        r"|history|exhibition|\bir\b|\besg\b|financ|shareholder|governance|messe|award|sustainab|quality|webinar|training|partner|distributor|vertrieb|sales|offices|faq|glossary|author|\btag\b",
        r"|新闻|关于|联系|招聘|公司|投资|ニュース|会社|採用|お問い合わせ|サステナ|環境|展示会|calendar"
    ))
    .is_match(&low)
    {
        s -= 4;
    }
    if url.matches('&').count() > 3 {
        s -= 2;
    }
    s
}

/// The address with its numbers and last word taken out: pages of one kind.
pub fn shape(url: &str) -> String {
    let path = crate::net::path(url);
    let path = path.split('?').next().unwrap_or(&path);
    let mut parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let depth = parts.len();
    parts.pop();
    let dir = re!(r"\d+").replace_all(&parts.join("/"), "#").into_owned();
    format!("{depth}:{dir}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_of_a_page() {
        let html = r##"<a class="x" href='../ds/A-1.pdf' title="Data sheet"><b>A&nbsp;1</b></a>
            <a href="#top">top</a><a href=/p?id=2&amp;l=en>Next</a>
            <script>var f = {"u":"\/files\/b.pdf"};</script><a href="javascript:go()">x</a>"##;
        let got = links(html, "https://m.com/p/a/index.html");
        assert_eq!(
            got,
            vec![
                (
                    "https://m.com/p/ds/A-1.pdf".to_owned(),
                    "A 1 Data sheet".to_owned()
                ),
                ("https://m.com/p?id=2&l=en".to_owned(), "Next".to_owned()),
                ("https://m.com/files/b.pdf".to_owned(), String::new()),
            ]
        );
    }

    #[test]
    fn what_a_link_promises() {
        assert!(paper_score("https://m.com/ds/R1.pdf", "Datenblatt") > 0);
        assert_eq!(paper_score("https://m.com/f/R1.pdf", "R1"), 0);
        assert!(paper_score("https://m.com/f/iso_9001.pdf", "") < 0);
        assert!(page_score("https://m.com/en/products/relays", "") > 0);
        assert!(page_score("https://m.com/careers", "") < 0);
        assert!(skipped("https://m.com/a.step") && skipped("https://m.com/login?x"));
        assert!(may_be_paper("https://m.com/dl.php?id=4", "规格书"));
        assert!(reserves(r#"<meta name="tdm-reservation" content="1">"#));
        assert!(reserves(r#"<META NAME="robots" content="index, noai">"#));
        assert!(!reserves(r#"<meta name="robots" content="noindex">"#));
    }

    #[test]
    fn old_charsets_and_sitemaps() {
        let body = b"<meta charset=\"shift_jis\"><a href=\"x.pdf\">\x90\xbb\x95\x69</a>";
        assert!(decode(&[], body).contains("製品"));
        let (l, index) = sitemap("<sitemapindex><sitemap><loc> https://m.com/a.xml </loc>");
        assert_eq!((l, index), (vec!["https://m.com/a.xml".to_owned()], true));
    }
}
