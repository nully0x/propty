use propty_core::Money;

use crate::domain::AuditPack;
use crate::ports::outbound::ExportedAudit;

use super::filename;

fn escape(value: &str) -> String {
    if value.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

pub fn render(pack: &AuditPack) -> ExportedAudit {
    let mut out = String::new();
    out.push_str("Date,Reference,Direction,Milestone,Description,Amount,Currency,Status,Created By,Verified By,Verified At,Dispute Reason\r\n");
    for item in &pack.transactions {
        let transaction = &item.transaction;
        let milestone = transaction
            .milestone_id
            .and_then(|id| {
                pack.milestones
                    .iter()
                    .find(|milestone| milestone.milestone_id == id)
                    .map(|milestone| milestone.title.as_str())
            })
            .unwrap_or("");
        let fields = [
            transaction.paid_at.format("%Y-%m-%d").to_string(),
            transaction.payment_reference.clone(),
            transaction.direction.as_str().to_owned(),
            milestone.to_owned(),
            transaction.description.clone(),
            Money::format_minor_units(transaction.amount.minor_units),
            transaction.amount.currency.as_str().to_owned(),
            transaction.status.as_str().to_owned(),
            item.created_by_name.clone(),
            item.acknowledged_by_name.clone().unwrap_or_default(),
            transaction
                .acknowledged_at
                .map(|at| at.to_rfc3339())
                .unwrap_or_default(),
            transaction.dispute_reason.clone().unwrap_or_default(),
        ];
        let line = fields
            .iter()
            .map(|field| escape(field))
            .collect::<Vec<_>>()
            .join(",");
        out.push_str(&line);
        out.push_str("\r\n");
    }
    ExportedAudit {
        bytes: out.into_bytes(),
        filename: filename(pack, "csv"),
        content_type: "text/csv".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::export::sample_pack;

    #[test]
    fn fields_with_commas_quotes_and_newlines_are_quoted_by_rfc_4180() {
        let pack = sample_pack();
        let csv = String::from_utf8(render(&pack).bytes).expect("UTF-8");
        assert!(
            csv.contains("\"First, \"\"corrected\"\" transfer\""),
            "{csv}"
        );
        assert!(csv.ends_with("\r\n"));
        assert!(csv.contains("2026-03-02"));
        assert!(csv.contains("650000.00"));
        assert!(csv.contains("E2E Client"));
        assert!(csv.contains("E2E Developer"));
    }
}
