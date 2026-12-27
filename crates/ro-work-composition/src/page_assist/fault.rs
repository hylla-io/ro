//! Model failures and costs in the panel's closed words.
use ro_core::work::model::{WorkModelEntry, WorkModelError, WorkModelProvider, WorkModelUsage};
use ro_ipc::page_assist::{PageAssistCostV1, PageAssistFaultV1, WorkModelFaultV1};
use ro_page_assist::cost;

/// A failed model call as the person can act on it.
pub(crate) fn model_fault(error: WorkModelError) -> PageAssistFaultV1 {
    let retry_after_ms = match error {
        WorkModelError::RateLimited { retry_after_ms } => {
            retry_after_ms.map(|ms| u32::try_from(ms).unwrap_or(u32::MAX))
        }
        _ => None,
    };
    let fault = match error {
        WorkModelError::MissingKey => WorkModelFaultV1::MissingKey,
        WorkModelError::Unauthorized => WorkModelFaultV1::KeyRefused,
        WorkModelError::OverBudget => WorkModelFaultV1::ProviderCredit,
        WorkModelError::PlanLimit => WorkModelFaultV1::PlanLimit,
        WorkModelError::RateLimited { .. } => WorkModelFaultV1::RateLimited,
        WorkModelError::Overloaded => WorkModelFaultV1::ProviderDown,
        // Under a SOCKS proxy ro's own requests are not sent, so the model
        // is not reached; `proxy_paused` says why.
        WorkModelError::Network | WorkModelError::Unsent | WorkModelError::ProxyPaused => {
            WorkModelFaultV1::Unreachable
        }
        WorkModelError::ContextTooLong => WorkModelFaultV1::TooLarge,
        WorkModelError::BadRequest | WorkModelError::Protocol | WorkModelError::Cancelled => {
            return PageAssistFaultV1::Unavailable
        }
    };
    PageAssistFaultV1::Model {
        fault,
        retry_after_ms,
        proxy_paused: error == WorkModelError::ProxyPaused,
    }
}

/// The provider as the cost line names it.
pub(crate) fn provider_name(provider: WorkModelProvider) -> &'static str {
    match provider {
        WorkModelProvider::OpenAi => "OpenAI",
        WorkModelProvider::Anthropic => "Anthropic",
        WorkModelProvider::Google => "Google",
        WorkModelProvider::DeepSeek => "DeepSeek",
        WorkModelProvider::OpenRouter => "OpenRouter",
        WorkModelProvider::XAi => "xAI",
        WorkModelProvider::Mistral => "Mistral",
        WorkModelProvider::Groq => "Groq",
        WorkModelProvider::Cerebras => "Cerebras",
        WorkModelProvider::Compatible => "your server",
    }
}

/// The cost line for a finished call.
pub(crate) fn cost(entry: &WorkModelEntry, usage: &WorkModelUsage) -> PageAssistCostV1 {
    let model = entry.display_name.clone();
    match entry.model.provider {
        _ if entry.is_free_compatible() => PageAssistCostV1::Local { model },
        provider => {
            let micros = usage.cost_micros.or_else(|| {
                entry.price.as_ref().map(|price| {
                    let cached = usage.cached_input_tokens.min(usage.input_tokens);
                    cost::estimate_micros(
                        usage.input_tokens - cached,
                        usage.output_tokens,
                        price.input,
                        price.output,
                    )
                    .saturating_add(cost::estimate_micros(
                        cached,
                        0,
                        price.cached_input,
                        0,
                    ))
                })
            });
            PageAssistCostV1::Byok {
                model,
                provider: provider_name(provider).to_owned(),
                usd: micros.map(cost::usd),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_cost_distinguishes_local_and_remote_compatible_servers() {
        let mut entry = ro_agentic::lead::models::builtin()
            .into_iter()
            .next()
            .unwrap();
        entry.model.provider = WorkModelProvider::Compatible;
        entry.price = Some(ro_core::work::model::WorkModelPrice {
            input: 0,
            cached_input: 0,
            output: 0,
        });
        let usage = WorkModelUsage {
            cost_micros: Some(9000),
            ..Default::default()
        };
        assert!(matches!(
            cost(&entry, &usage),
            PageAssistCostV1::Local { .. }
        ));
        entry.price = None;
        assert!(matches!(
            cost(&entry, &usage),
            PageAssistCostV1::Byok { usd: Some(_), .. }
        ));
        assert!(matches!(
            cost(&entry, &WorkModelUsage::default()),
            PageAssistCostV1::Byok { usd: None, .. }
        ));
    }

    #[test]
    fn faults_keep_the_retry_hint() {
        assert_eq!(
            model_fault(WorkModelError::RateLimited {
                retry_after_ms: Some(7_000)
            }),
            PageAssistFaultV1::Model {
                fault: WorkModelFaultV1::RateLimited,
                retry_after_ms: Some(7_000),
                proxy_paused: false,
            }
        );
        assert_eq!(
            model_fault(WorkModelError::MissingKey),
            PageAssistFaultV1::Model {
                fault: WorkModelFaultV1::MissingKey,
                retry_after_ms: None,
                proxy_paused: false,
            }
        );
        assert_eq!(
            model_fault(WorkModelError::RateLimited {
                retry_after_ms: Some(u64::MAX)
            }),
            PageAssistFaultV1::Model {
                fault: WorkModelFaultV1::RateLimited,
                retry_after_ms: Some(u32::MAX),
                proxy_paused: false,
            }
        );
        assert_eq!(
            model_fault(WorkModelError::Protocol),
            PageAssistFaultV1::Unavailable
        );
    }

    #[test]
    fn a_paused_proxy_is_not_called_a_lost_connection() {
        // Under a SOCKS proxy nothing is sent: the panel must say why, not
        // "check your connection".
        assert_ne!(
            model_fault(WorkModelError::ProxyPaused),
            model_fault(WorkModelError::Network)
        );
        assert_eq!(
            model_fault(WorkModelError::ProxyPaused),
            PageAssistFaultV1::Model {
                fault: WorkModelFaultV1::Unreachable,
                retry_after_ms: None,
                proxy_paused: true,
            }
        );
    }
}
