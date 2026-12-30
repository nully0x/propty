use std::fmt::Write as _;

use propty_core::{Money, TransactionStatus};

use crate::domain::{AuditPack, AuditTransaction, BudgetSummary};
use crate::ports::outbound::ExportedAudit;

use super::filename;

const PAGE_W: f64 = 612.0;
const PAGE_H: f64 = 792.0;
const MARGIN: f64 = 48.0;
const CONTENT_BOTTOM: f64 = 54.0;
const FOOTER_TEXT: &str =
    "Off-platform payments recorded and acknowledged via dual-party sign-off on Propty.";

struct Pdf {
    pages: Vec<Vec<String>>,
    y: f64,
}

impl Pdf {
    fn new() -> Self {
        Pdf {
            pages: vec![Vec::new()],
            y: PAGE_H - MARGIN,
        }
    }

    fn add(&mut self, op: String) {
        if let Some(page) = self.pages.last_mut() {
            page.push(op);
        }
    }

    fn text(&mut self, x: f64, y: f64, size: f64, bold: bool, value: &str) {
        let font = if bold { "F2" } else { "F1" };
        self.add(format!(
            "BT /{font} {size} Tf {x:.2} {y:.2} Td {} Tj ET",
            escape(value)
        ));
    }

    fn line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64) {
        self.add(format!(
            "0.82 0.84 0.83 RG 0.5 w {x1:.2} {y1:.2} m {x2:.2} {y2:.2} l S"
        ));
    }

    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, color: (f64, f64, f64)) {
        self.add(format!(
            "{:.3} {:.3} {:.3} rg {x:.2} {y:.2} {w:.2} {h:.2} re f 0 0 0 rg",
            color.0, color.1, color.2
        ));
    }

    fn ensure(&mut self, needed: f64) {
        if self.y - needed < CONTENT_BOTTOM {
            self.footer();
            self.pages.push(Vec::new());
            self.y = PAGE_H - MARGIN;
        }
    }

    fn footer(&mut self) {
        let number = self.pages.len();
        self.add("0.45 0.5 0.48 rg".into());
        self.add(format!(
            "BT /F1 7 Tf {MARGIN:.2} 30 Td {} Tj ET",
            escape(FOOTER_TEXT)
        ));
        self.add(format!(
            "BT /F1 7 Tf {:.2} 30 Td ({number}) Tj ET",
            PAGE_W - MARGIN - 8.0
        ));
        self.add("0 0 0 rg".into());
    }

    fn finish(mut self) -> Vec<u8> {
        self.footer();
        let page_count = self.pages.len();
        let total = 4 + page_count * 2;
        let mut objects: Vec<String> = vec![String::new(); total];
        objects[0] = "<< /Type /Catalog /Pages 2 0 R >>".into();
        let kids = (0..page_count)
            .map(|index| format!("{} 0 R", 5 + index * 2))
            .collect::<Vec<_>>()
            .join(" ");
        objects[1] = format!("<< /Type /Pages /Kids [{kids}] /Count {page_count} >>");
        objects[2] =
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .into();
        objects[3] = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".into();
        for (index, ops) in self.pages.iter().enumerate() {
            let page_id = 5 + index * 2;
            let content_id = 6 + index * 2;
            objects[page_id - 1] = format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {content_id} 0 R >>"
            );
            let content = ops.join("\n");
            objects[content_id - 1] = format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            );
        }
        let mut out = String::from("%PDF-1.4\n");
        let mut offsets = vec![0usize; total + 1];
        for (index, object) in objects.iter().enumerate() {
            let id = index + 1;
            offsets[id] = out.len();
            let _ = writeln!(out, "{id} 0 obj\n{object}\nendobj");
        }
        let xref = out.len();
        let _ = writeln!(out, "xref\n0 {}", total + 1);
        out.push_str("0000000000 65535 f \n");
        for offset in offsets.iter().skip(1) {
            let _ = writeln!(out, "{:010} 00000 n ", offset);
        }
        let _ = writeln!(
            out,
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",
            total + 1
        );
        out.into_bytes()
    }
}

fn escape(value: &str) -> String {
    let mut out = String::from("(");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\n' | '\r' | '\t' => out.push(' '),
            ch if (32..=126).contains(&(ch as u32)) => out.push(ch),
            ch if (160..=255).contains(&(ch as u32)) => {
                let _ = write!(out, "\\{:03o}", ch as u32);
            }
            _ => out.push('?'),
        }
    }
    out.push(')');
    out
}

fn fit(value: &str, width: f64, size: f64) -> String {
    let max_chars = (width / (size * 0.52)).floor().max(1.0) as usize;
    if value.chars().count() <= max_chars {
        return value.to_owned();
    }
    let mut result: String = value.chars().take(max_chars.saturating_sub(3)).collect();
    result.push_str("...");
    result
}

fn draw_header(pdf: &mut Pdf, pack: &AuditPack) {
    pdf.ensure(110.0);
    pdf.text(MARGIN, pdf.y, 16.0, true, "Propty Verified Ledger Report");
    pdf.y -= 22.0;
    pdf.text(MARGIN, pdf.y, 12.0, true, &pack.project_name);
    pdf.y -= 15.0;
    if let Some(location) = &pack.project_location {
        pdf.text(MARGIN, pdf.y, 9.0, false, location);
        pdf.y -= 13.0;
    }
    pdf.text(
        MARGIN,
        pdf.y,
        9.0,
        false,
        &format!(
            "Generated: {}",
            pack.generated_at.format("%Y-%m-%d %H:%M UTC")
        ),
    );
    pdf.y -= 13.0;
    pdf.text(
        MARGIN,
        pdf.y,
        9.0,
        false,
        &format!("Requested by: {}", pack.requested_by),
    );
    pdf.y -= 24.0;
}

fn money_text(money: &Money) -> String {
    format!(
        "{} {}",
        money.currency.as_str(),
        Money::format_minor_units(money.minor_units)
    )
}

fn draw_summary(pdf: &mut Pdf, summary: &BudgetSummary) {
    pdf.ensure(140.0);
    pdf.text(MARGIN, pdf.y, 12.0, true, "Executive Summary");
    pdf.y -= 16.0;
    let rows = [
        ("Planned Budget", money_text(&summary.planned_budget)),
        ("Verified Paid", money_text(&summary.verified_paid)),
        ("Pending Sign-off", money_text(&summary.pending_amount)),
        ("Disputed", money_text(&summary.disputed_amount)),
        ("Remaining Budget", money_text(&summary.remaining_budget)),
    ];
    for (label, value) in rows {
        pdf.line(MARGIN, pdf.y - 3.0, PAGE_W - MARGIN, pdf.y - 3.0);
        pdf.text(MARGIN + 2.0, pdf.y, 9.0, false, label);
        pdf.text(300.0, pdf.y, 9.0, true, &value);
        pdf.y -= 15.0;
    }
    pdf.line(MARGIN, pdf.y - 2.0, PAGE_W - MARGIN, pdf.y - 2.0);
    pdf.y -= 24.0;
}

fn draw_milestone_header(pdf: &mut Pdf) {
    let columns = [
        ("Milestone", 48.0, 170.0),
        ("Seq", 218.0, 28.0),
        ("Allocated", 246.0, 84.0),
        ("Verified", 330.0, 84.0),
        ("Pending", 414.0, 70.0),
        ("Remaining", 484.0, 80.0),
    ];
    for (label, x, width) in columns {
        pdf.text(x, pdf.y, 8.0, true, &fit(label, width - 4.0, 8.0));
    }
    pdf.y -= 5.0;
    pdf.line(MARGIN, pdf.y, PAGE_W - MARGIN, pdf.y);
    pdf.y -= 12.0;
}

fn draw_milestones(pdf: &mut Pdf, pack: &AuditPack) {
    pdf.ensure(80.0);
    pdf.text(MARGIN, pdf.y, 12.0, true, "Milestone Breakdown");
    pdf.y -= 16.0;
    draw_milestone_header(pdf);
    for milestone in &pack.milestones {
        pdf.ensure(20.0);
        let allocated = milestone
            .allocated_budget
            .as_ref()
            .map(|money| Money::format_minor_units(money.minor_units))
            .unwrap_or_else(|| "-".into());
        let remaining = milestone
            .remaining_budget
            .as_ref()
            .map(|money| Money::format_minor_units(money.minor_units))
            .unwrap_or_else(|| "-".into());
        let values = [
            (48.0, 170.0, milestone.title.clone(), false),
            (218.0, 28.0, milestone.sequence_order.to_string(), false),
            (246.0, 84.0, allocated, false),
            (
                330.0,
                84.0,
                Money::format_minor_units(milestone.verified_paid.minor_units),
                false,
            ),
            (
                414.0,
                70.0,
                Money::format_minor_units(milestone.pending_amount.minor_units),
                false,
            ),
            (484.0, 80.0, remaining, false),
        ];
        for (x, width, value, bold) in values {
            pdf.text(x, pdf.y, 8.0, bold, &fit(&value, width - 4.0, 8.0));
        }
        pdf.y -= 5.0;
        pdf.line(MARGIN, pdf.y, PAGE_W - MARGIN, pdf.y);
        pdf.y -= 12.0;
    }
    if pack.milestones.is_empty() {
        pdf.text(MARGIN, pdf.y, 8.0, false, "No milestones.");
        pdf.y -= 14.0;
    }
    pdf.y -= 12.0;
}

fn status_colors(status: TransactionStatus) -> (f64, f64, f64) {
    match status {
        TransactionStatus::Pending => (0.98, 0.94, 0.80),
        TransactionStatus::Verified => (0.85, 0.94, 0.92),
        TransactionStatus::Disputed => (0.97, 0.90, 0.88),
        TransactionStatus::Voided => (0.92, 0.93, 0.92),
    }
}

fn draw_transaction_header(pdf: &mut Pdf) {
    let columns = [
        ("Date", 48.0, 46.0),
        ("Reference", 94.0, 78.0),
        ("Direction", 172.0, 50.0),
        ("Milestone", 222.0, 62.0),
        ("Amount", 284.0, 64.0),
        ("Status", 348.0, 48.0),
        ("Created By", 396.0, 84.0),
        ("Verified By", 480.0, 84.0),
    ];
    for (label, x, width) in columns {
        pdf.text(x, pdf.y, 8.0, true, &fit(label, width - 4.0, 8.0));
    }
    pdf.y -= 5.0;
    pdf.line(MARGIN, pdf.y, PAGE_W - MARGIN, pdf.y);
    pdf.y -= 12.0;
}

fn draw_transactions(pdf: &mut Pdf, pack: &AuditPack) {
    pdf.ensure(80.0);
    pdf.text(MARGIN, pdf.y, 12.0, true, "Transaction Ledger");
    pdf.y -= 16.0;
    draw_transaction_header(pdf);
    if pack.transactions.is_empty() {
        pdf.text(MARGIN, pdf.y, 8.0, false, "No transactions.");
        pdf.y -= 14.0;
        return;
    }
    for item in &pack.transactions {
        if pdf.y - 20.0 < CONTENT_BOTTOM {
            pdf.footer();
            pdf.y = PAGE_H - MARGIN;
            pdf.pages.push(Vec::new());
            draw_transaction_header(pdf);
        }
        let transaction = &item.transaction;
        let milestone = transaction.milestone_id.and_then(|id| {
            pack.milestones
                .iter()
                .find(|milestone| milestone.milestone_id == id)
                .map(|milestone| milestone.title.as_str())
        });
        let created_by = item.created_by_name.as_str();
        let verified_by = item.acknowledged_by_name.as_deref().unwrap_or("-");
        let row = [
            (
                48.0,
                46.0,
                transaction.paid_at.format("%Y-%m-%d").to_string(),
            ),
            (94.0, 78.0, transaction.payment_reference.clone()),
            (172.0, 50.0, transaction.direction.as_str().to_owned()),
            (222.0, 62.0, milestone.unwrap_or("-").to_owned()),
            (
                284.0,
                64.0,
                Money::format_minor_units(transaction.amount.minor_units),
            ),
            (396.0, 84.0, created_by.to_owned()),
            (480.0, 84.0, verified_by.to_owned()),
        ];
        for (x, width, value) in row {
            pdf.text(x, pdf.y, 7.0, false, &fit(&value, width - 4.0, 7.0));
        }
        let badge_text = transaction.status.as_str().to_uppercase();
        let (x, width) = (348.0, 48.0);
        pdf.rect(
            x,
            pdf.y - 2.5,
            width - 4.0,
            11.0,
            status_colors(transaction.status),
        );
        pdf.text(
            x + 2.0,
            pdf.y,
            7.0,
            true,
            &fit(&badge_text, width - 8.0, 7.0),
        );
        pdf.y -= 5.0;
        pdf.line(MARGIN, pdf.y, PAGE_W - MARGIN, pdf.y);
        pdf.y -= 12.0;
        let _ = item as &AuditTransaction;
    }
}

pub fn render(pack: &AuditPack) -> ExportedAudit {
    let mut pdf = Pdf::new();
    draw_header(&mut pdf, pack);
    draw_summary(&mut pdf, &pack.summary);
    draw_milestones(&mut pdf, pack);
    draw_transactions(&mut pdf, pack);
    let bytes = pdf.finish();
    ExportedAudit {
        bytes,
        filename: filename(pack, "pdf"),
        content_type: "application/pdf".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::export::sample_pack;

    #[test]
    fn the_report_has_the_sections_totals_names_and_disclaimer() {
        let pack = sample_pack();
        let rendered = render(&pack);
        let text = String::from_utf8_lossy(&rendered.bytes);
        assert!(text.starts_with("%PDF-1.4"));
        assert!(text.ends_with("%%EOF\n"));
        assert!(text.contains("Propty Verified Ledger Report"));
        assert!(text.contains("Lekki Villa"));
        assert!(text.contains("Plot 7, Lekki"));
        assert!(text.contains("Requested by: E2E Developer"));
        assert!(text.contains("Planned Budget"));
        assert!(text.contains("Verified Paid"));
        assert!(text.contains("650000.00"));
        assert!(text.contains("1000000.00"));
        assert!(text.contains("Pending Sign-off"));
        assert!(text.contains("Disputed"));
        assert!(text.contains("Remaining Budget"));
        assert!(text.contains("Milestone Breakdown"));
        assert!(text.contains("Foundation"));
        assert!(text.contains("Transaction Ledger"));
        assert!(text.contains("BANK-REF-2"));
        assert!(text.contains("E2E Client"));
        assert!(text.contains("E2E Developer"));
        assert!(text.contains("VERIFIED"));
        assert!(text.contains("dual-party sign-off on Propty"));
        assert!(rendered.filename.starts_with("propty-audit-lekki-villa-"));
        assert!(rendered.filename.ends_with(".pdf"));
        assert_eq!(rendered.content_type, "application/pdf");
    }

    #[test]
    fn a_control_character_in_a_name_is_escaped_not_injected() {
        let escaped = escape("A (B) \\ C");
        assert_eq!(escaped, "(A \\(B\\) \\\\ C)");
        let mut pack = sample_pack();
        pack.transactions[0].created_by_name = "Ada".into();
        let rendered = render(&pack);
        assert!(String::from_utf8_lossy(&rendered.bytes).contains("(Ada) Tj"));
    }
}
