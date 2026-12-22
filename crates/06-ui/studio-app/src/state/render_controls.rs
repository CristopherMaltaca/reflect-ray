//! Editable render settings kept separate from the immutable request snapshot.
use protocol::{RenderSettings, RenderStatus};

#[derive(Clone, Debug)]
pub struct RenderConfigDraft {
    pub settings: RenderSettings,
}

impl Default for RenderConfigDraft {
    fn default() -> Self {
        Self {
            settings: RenderSettings {
                width: 640,
                height: 400,
                samples_per_pixel: 1,
                seed: 0,
                max_bounces: 2,
                denoise: false,
                upscale: false,
            },
        }
    }
}

impl RenderConfigDraft {
    pub fn validate(&self) -> Result<(), String> {
        self.settings.validate().map_err(|error| error.message)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderActions {
    pub can_start: bool,
    pub can_cancel: bool,
    pub can_query: bool,
}

pub fn actions_for(status: RenderStatus) -> RenderActions {
    let active = matches!(
        status,
        RenderStatus::Preparing
            | RenderStatus::Rendering
            | RenderStatus::Denoising
            | RenderStatus::Upscaling
    );
    RenderActions {
        can_start: !active,
        can_cancel: active,
        can_query: status != RenderStatus::Idle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_contract_supported_positive_parameters() {
        let mut draft = RenderConfigDraft::default();
        assert!(draft.validate().is_ok());
        draft.settings.width = 0;
        assert!(draft.validate().unwrap_err().contains("positivos"));
        draft.settings.width = 640;
        draft.settings.height = 0;
        assert!(draft.validate().is_err());
        draft.settings.height = 400;
        draft.settings.samples_per_pixel = 0;
        assert!(draft.validate().is_err());
        draft.settings.samples_per_pixel = 1;
        draft.settings.max_bounces = 0;
        assert!(draft.validate().is_err());
    }

    #[test]
    fn action_availability_follows_render_lifecycle() {
        for status in [
            RenderStatus::Preparing,
            RenderStatus::Rendering,
            RenderStatus::Denoising,
            RenderStatus::Upscaling,
        ] {
            assert_eq!(
                actions_for(status),
                RenderActions {
                    can_start: false,
                    can_cancel: true,
                    can_query: true,
                }
            );
        }
        for status in [
            RenderStatus::Idle,
            RenderStatus::Completed,
            RenderStatus::Cancelled,
            RenderStatus::Failed,
        ] {
            assert!(actions_for(status).can_start);
            assert!(!actions_for(status).can_cancel);
        }
    }
}
