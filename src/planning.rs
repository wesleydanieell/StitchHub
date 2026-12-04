use crate::{
    devices::Device,
    hoops::{Hoop, Profile},
    timing::Timing,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reference {
    #[default]
    Automatic,
    Model(Profile),
    Device(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSettings {
    pub timing: Timing,
    pub custom: Vec<Hoop>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub reference: Reference,
    pub models: BTreeMap<Profile, ModelSettings>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planning {
    pub profile: Profile,
    pub name: String,
    pub timing: Option<Timing>,
    pub hoops: Vec<Hoop>,
}

impl Settings {
    pub fn model(&self, profile: Profile) -> ModelSettings {
        let model = profile.model();
        let max = model.maximum_ppm().unwrap_or(850);
        let mut settings = self.models.get(&model).cloned().unwrap_or(ModelSettings {
            timing: Timing {
                ppm: if max == 1050 { 750 } else { 600 },
                change_seconds: 30,
            },
            custom: vec![],
        });
        settings.timing.ppm = settings.timing.ppm.clamp(1, max);
        settings.timing.change_seconds = settings.timing.change_seconds.min(3600);
        let mut hoops = model.hoops().to_vec();
        settings.custom.retain(|h| {
            let valid = valid_custom(model, *h) && !hoops.contains(h);
            if valid {
                hoops.push(*h);
            }
            valid
        });
        settings.custom.truncate(24);
        settings
    }
    pub fn plan(&self, profile: Profile, timing: Option<Timing>, name: String) -> Planning {
        let mut hoops = profile.hoops().to_vec();
        hoops.extend(self.model(profile).custom);
        Planning {
            profile,
            name,
            timing,
            hoops,
        }
    }
    fn model_plan(&self, model: Profile) -> Planning {
        self.plan(
            model,
            model.maximum_ppm().map(|_| self.model(model).timing),
            model.name().into(),
        )
    }
    fn device_plan(&self, device: &Device) -> Planning {
        self.plan(
            device.profile(),
            device.timing,
            format!("{} · {}", device.name, device.profile().name()),
        )
    }
    pub fn resolve(&self, active: Option<&Device>, devices: &[Device]) -> Planning {
        match &self.reference {
            Reference::Automatic => active.map_or_else(
                || self.model_plan(Profile::Reference),
                |d| self.device_plan(d),
            ),
            Reference::Model(model) => self.model_plan(*model),
            Reference::Device(id) => devices.iter().find(|d| &d.id == id).map_or_else(
                || {
                    let mut plan = self.model_plan(Profile::Unknown);
                    plan.name = "Máquina de referência indisponível".into();
                    plan
                },
                |d| self.device_plan(d),
            ),
        }
    }
}

pub fn valid_custom(profile: Profile, hoop: Hoop) -> bool {
    profile.area().is_some_and(|area| {
        hoop.width > 0 && hoop.height > 0 && hoop.width <= area.width && hoop.height <= area.height
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_reference_is_independent_and_custom_hoops_are_scoped() {
        let mut settings = Settings {
            reference: Reference::Model(Profile::Bp2150l),
            ..Default::default()
        };
        let custom = Hoop {
            width: 1250,
            height: 1750,
        };
        settings.models.insert(
            Profile::Bp2150l,
            ModelSettings {
                timing: Timing {
                    ppm: 900,
                    change_seconds: 15,
                },
                custom: vec![
                    custom,
                    custom,
                    Hoop {
                        width: 3000,
                        height: 5000,
                    },
                ],
            },
        );
        let plan = settings.resolve(None, &[]);
        assert_eq!(plan.hoops.len(), 10);
        assert_eq!(plan.timing.unwrap().ppm, 900);
        assert!(plan.hoops.contains(&custom));
        assert!(
            !settings
                .model_plan(Profile::Bp1530l)
                .hoops
                .contains(&custom)
        );
        assert_eq!(settings.model_plan(Profile::Bp3700).hoops.len(), 12);
        let bytes = serde_json::to_vec(&settings).unwrap();
        let restored: Settings = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(restored.resolve(None, &[]), plan);
        let machine = Device {
            id: "a".into(),
            name: "test".into(),
            host: "10.42.0.2".parse().unwrap(),
            firmware: String::new(),
            width: 1600,
            height: 2600,
            model: 56,
            timing: Some(Timing::REFERENCE),
        };
        assert_eq!(settings.resolve(Some(&machine), &[]), plan);
        settings.reference = Reference::Automatic;
        assert_eq!(
            settings.resolve(Some(&machine), &[]).profile,
            Profile::Bp1530l
        );
        settings.reference = Reference::Device("a".into());
        assert_eq!(
            settings
                .resolve(None, std::slice::from_ref(&machine))
                .timing,
            Some(Timing::REFERENCE)
        );
        assert!(settings.resolve(None, &[]).hoops.is_empty());
    }
}
