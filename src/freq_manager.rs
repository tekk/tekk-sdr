use egui::Color32;
use serde::{Deserialize, Serialize};

use crate::dsp::demod::DemodMode;
use crate::geo_presets::{build_localized_bookmarks, GeoLocationInfo};

pub const CURRENT_PRESET_SCHEMA_VERSION: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BandPlanRegion {
    #[default]
    ItuR1,
    ItuR2,
    ItuR3,
    Japan,
}

impl BandPlanRegion {
    pub fn from_geo(country_code: &str, continent_code: &str, longitude: f64) -> Self {
        let cc = country_code.trim().to_uppercase();
        let cont = continent_code.trim().to_uppercase();
        if cc == "JP" {
            return Self::Japan;
        }
        if matches!(
            cc.as_str(),
            "US" | "CA" | "MX" | "BR" | "AR" | "CL" | "CO" | "PE" | "UY" | "PY" | "BO" | "EC"
                | "VE" | "CR" | "PA" | "GT" | "SV" | "HN" | "NI" | "CU" | "DO" | "PR" | "JM"
        ) || matches!(cont.as_str(), "NA" | "SA")
            || (cont.is_empty() && longitude < -32.0)
        {
            return Self::ItuR2;
        }
        if matches!(
            cc.as_str(),
            "AU" | "NZ" | "KR" | "CN" | "TW" | "HK" | "MO" | "SG" | "MY" | "TH" | "VN" | "PH"
                | "ID" | "IN" | "PK" | "BD" | "LK" | "NP"
        ) || cont == "OC"
            || (cont == "AS" && longitude >= 65.0)
            || (cont.is_empty() && longitude >= 95.0)
        {
            return Self::ItuR3;
        }
        Self::ItuR1
    }

    pub fn allocations(self) -> &'static [BandAllocation] {
        match self {
            Self::ItuR1 => ITU_R1_BAND_PLAN,
            Self::ItuR2 => ITU_R2_BAND_PLAN,
            Self::ItuR3 => ITU_R3_BAND_PLAN,
            Self::Japan => JAPAN_BAND_PLAN,
        }
    }
}

pub const LIST_GENERAL: &str = "General";
pub const LIST_FM_BROADCAST: &str = "FM Broadcast";
pub const LIST_AVIATION_MARINE: &str = "Aviation & Marine";
pub const LIST_AMATEUR_RADIO: &str = "Amateur Radio";
pub const LIST_SATELLITES: &str = "Satellites";
pub const LIST_ISM_PMR: &str = "ISM & PMR";

pub fn canonical_lists() -> Vec<String> {
    vec![
        LIST_GENERAL.to_string(),
        LIST_FM_BROADCAST.to_string(),
        LIST_AVIATION_MARINE.to_string(),
        LIST_AMATEUR_RADIO.to_string(),
        LIST_SATELLITES.to_string(),
        LIST_ISM_PMR.to_string(),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrequencyBookmark {
    pub name: String,
    pub list_name: String,
    pub frequency_hz: u64,
    pub bandwidth_hz: f32,
    pub mode: DemodMode,
    #[serde(default)]
    pub user_custom: bool,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, Copy)]
pub struct BandAllocation {
    pub name: &'static str,
    pub category: BandCategory,
    pub start_hz: u64,
    pub end_hz: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BandCategory {
    Broadcast,
    Amateur,
    Aviation,
    Marine,
    IsmPmr,
    SatelliteNav,
}

impl BandCategory {
    pub fn color(self) -> Color32 {
        match self {
            BandCategory::Broadcast => Color32::from_rgb(56, 139, 253),
            BandCategory::Amateur => Color32::from_rgb(46, 194, 126),
            BandCategory::Aviation => Color32::from_rgb(54, 197, 240),
            BandCategory::Marine => Color32::from_rgb(38, 166, 154),
            BandCategory::IsmPmr => Color32::from_rgb(245, 159, 0),
            BandCategory::SatelliteNav => Color32::from_rgb(174, 129, 255),
        }
    }
}

pub const ITU_R1_BAND_PLAN: &[BandAllocation] = &[
    BandAllocation {
        name: "LW Broadcast",
        category: BandCategory::Broadcast,
        start_hz: 148_500,
        end_hz: 283_500,
    },
    BandAllocation {
        name: "MW Broadcast",
        category: BandCategory::Broadcast,
        start_hz: 526_500,
        end_hz: 1_606_500,
    },
    BandAllocation {
        name: "160m Amateur",
        category: BandCategory::Amateur,
        start_hz: 1_810_000,
        end_hz: 2_000_000,
    },
    BandAllocation {
        name: "80m Amateur",
        category: BandCategory::Amateur,
        start_hz: 3_500_000,
        end_hz: 3_800_000,
    },
    BandAllocation {
        name: "40m Amateur",
        category: BandCategory::Amateur,
        start_hz: 7_000_000,
        end_hz: 7_200_000,
    },
    BandAllocation {
        name: "20m Amateur",
        category: BandCategory::Amateur,
        start_hz: 14_000_000,
        end_hz: 14_350_000,
    },
    BandAllocation {
        name: "15m Amateur",
        category: BandCategory::Amateur,
        start_hz: 21_000_000,
        end_hz: 21_450_000,
    },
    BandAllocation {
        name: "CB Radio",
        category: BandCategory::IsmPmr,
        start_hz: 26_965_000,
        end_hz: 27_405_000,
    },
    BandAllocation {
        name: "10m Amateur",
        category: BandCategory::Amateur,
        start_hz: 28_000_000,
        end_hz: 29_700_000,
    },
    BandAllocation {
        name: "6m Amateur",
        category: BandCategory::Amateur,
        start_hz: 50_000_000,
        end_hz: 52_000_000,
    },
    BandAllocation {
        name: "4m Amateur",
        category: BandCategory::Amateur,
        start_hz: 70_000_000,
        end_hz: 70_500_000,
    },
    BandAllocation {
        name: "FM Broadcast",
        category: BandCategory::Broadcast,
        start_hz: 87_500_000,
        end_hz: 108_000_000,
    },
    BandAllocation {
        name: "VOR / ILS Nav",
        category: BandCategory::Aviation,
        start_hz: 108_000_000,
        end_hz: 117_975_000,
    },
    BandAllocation {
        name: "Airband Voice",
        category: BandCategory::Aviation,
        start_hz: 118_000_000,
        end_hz: 137_000_000,
    },
    BandAllocation {
        name: "Weather Sat",
        category: BandCategory::SatelliteNav,
        start_hz: 137_000_000,
        end_hz: 138_000_000,
    },
    BandAllocation {
        name: "2m Amateur",
        category: BandCategory::Amateur,
        start_hz: 144_000_000,
        end_hz: 146_000_000,
    },
    BandAllocation {
        name: "Marine VHF",
        category: BandCategory::Marine,
        start_hz: 156_000_000,
        end_hz: 162_050_000,
    },
    BandAllocation {
        name: "DAB+ Band III",
        category: BandCategory::Broadcast,
        start_hz: 174_000_000,
        end_hz: 230_000_000,
    },
    BandAllocation {
        name: "Radiosondes",
        category: BandCategory::SatelliteNav,
        start_hz: 400_150_000,
        end_hz: 406_000_000,
    },
    BandAllocation {
        name: "70cm Amateur",
        category: BandCategory::Amateur,
        start_hz: 430_000_000,
        end_hz: 440_000_000,
    },
    BandAllocation {
        name: "ISM 433 MHz",
        category: BandCategory::IsmPmr,
        start_hz: 433_050_000,
        end_hz: 434_790_000,
    },
    BandAllocation {
        name: "PMR446",
        category: BandCategory::IsmPmr,
        start_hz: 446_000_000,
        end_hz: 446_200_000,
    },
    BandAllocation {
        name: "QO-100 LNB IF",
        category: BandCategory::SatelliteNav,
        start_hz: 739_000_000,
        end_hz: 740_500_000,
    },
    BandAllocation {
        name: "ISM / LoRa 868",
        category: BandCategory::IsmPmr,
        start_hz: 863_000_000,
        end_hz: 870_000_000,
    },
    BandAllocation {
        name: "ADS-B / Mode-S",
        category: BandCategory::Aviation,
        start_hz: 1_088_000_000,
        end_hz: 1_092_000_000,
    },
    BandAllocation {
        name: "23cm Amateur",
        category: BandCategory::Amateur,
        start_hz: 1_240_000_000,
        end_hz: 1_300_000_000,
    },
    BandAllocation {
        name: "Inmarsat L-Band",
        category: BandCategory::SatelliteNav,
        start_hz: 1_525_000_000,
        end_hz: 1_559_000_000,
    },
    BandAllocation {
        name: "GPS L1 / Galileo E1",
        category: BandCategory::SatelliteNav,
        start_hz: 1_574_000_000,
        end_hz: 1_577_000_000,
    },
    BandAllocation {
        name: "GLONASS L1",
        category: BandCategory::SatelliteNav,
        start_hz: 1_598_000_000,
        end_hz: 1_606_000_000,
    },
    BandAllocation {
        name: "Iridium L-Band",
        category: BandCategory::SatelliteNav,
        start_hz: 1_616_000_000,
        end_hz: 1_626_500_000,
    },
    BandAllocation {
        name: "Weather Sat HRPT",
        category: BandCategory::SatelliteNav,
        start_hz: 1_690_000_000,
        end_hz: 1_710_000_000,
    },
    BandAllocation {
        name: "2.4 GHz ISM",
        category: BandCategory::IsmPmr,
        start_hz: 2_400_000_000,
        end_hz: 2_483_500_000,
    },
];

pub const ITU_R2_BAND_PLAN: &[BandAllocation] = &[
    BandAllocation {
        name: "AM Broadcast",
        category: BandCategory::Broadcast,
        start_hz: 530_000,
        end_hz: 1_705_000,
    },
    BandAllocation {
        name: "160m Amateur",
        category: BandCategory::Amateur,
        start_hz: 1_800_000,
        end_hz: 2_000_000,
    },
    BandAllocation {
        name: "80m Amateur",
        category: BandCategory::Amateur,
        start_hz: 3_500_000,
        end_hz: 4_000_000,
    },
    BandAllocation {
        name: "40m Amateur",
        category: BandCategory::Amateur,
        start_hz: 7_000_000,
        end_hz: 7_300_000,
    },
    BandAllocation {
        name: "20m Amateur",
        category: BandCategory::Amateur,
        start_hz: 14_000_000,
        end_hz: 14_350_000,
    },
    BandAllocation {
        name: "15m Amateur",
        category: BandCategory::Amateur,
        start_hz: 21_000_000,
        end_hz: 21_450_000,
    },
    BandAllocation {
        name: "CB Radio",
        category: BandCategory::IsmPmr,
        start_hz: 26_965_000,
        end_hz: 27_405_000,
    },
    BandAllocation {
        name: "10m Amateur",
        category: BandCategory::Amateur,
        start_hz: 28_000_000,
        end_hz: 29_700_000,
    },
    BandAllocation {
        name: "6m Amateur",
        category: BandCategory::Amateur,
        start_hz: 50_000_000,
        end_hz: 54_000_000,
    },
    BandAllocation {
        name: "FM Broadcast",
        category: BandCategory::Broadcast,
        start_hz: 87_900_000,
        end_hz: 107_900_000,
    },
    BandAllocation {
        name: "VOR / ILS Nav",
        category: BandCategory::Aviation,
        start_hz: 108_000_000,
        end_hz: 117_975_000,
    },
    BandAllocation {
        name: "Airband Voice",
        category: BandCategory::Aviation,
        start_hz: 118_000_000,
        end_hz: 137_000_000,
    },
    BandAllocation {
        name: "Weather Sat",
        category: BandCategory::SatelliteNav,
        start_hz: 137_000_000,
        end_hz: 138_000_000,
    },
    BandAllocation {
        name: "2m Amateur",
        category: BandCategory::Amateur,
        start_hz: 144_000_000,
        end_hz: 148_000_000,
    },
    BandAllocation {
        name: "MURS VHF",
        category: BandCategory::IsmPmr,
        start_hz: 151_820_000,
        end_hz: 154_600_000,
    },
    BandAllocation {
        name: "Marine VHF",
        category: BandCategory::Marine,
        start_hz: 156_000_000,
        end_hz: 162_050_000,
    },
    BandAllocation {
        name: "NOAA WX",
        category: BandCategory::Marine,
        start_hz: 162_400_000,
        end_hz: 162_550_000,
    },
    BandAllocation {
        name: "1.25m Amateur",
        category: BandCategory::Amateur,
        start_hz: 222_000_000,
        end_hz: 225_000_000,
    },
    BandAllocation {
        name: "ISM 315 MHz",
        category: BandCategory::IsmPmr,
        start_hz: 314_000_000,
        end_hz: 316_000_000,
    },
    BandAllocation {
        name: "Radiosondes",
        category: BandCategory::SatelliteNav,
        start_hz: 400_150_000,
        end_hz: 406_000_000,
    },
    BandAllocation {
        name: "70cm Amateur",
        category: BandCategory::Amateur,
        start_hz: 420_000_000,
        end_hz: 450_000_000,
    },
    BandAllocation {
        name: "FRS / GMRS",
        category: BandCategory::IsmPmr,
        start_hz: 462_550_000,
        end_hz: 467_725_000,
    },
    BandAllocation {
        name: "ISM / LoRa 915",
        category: BandCategory::IsmPmr,
        start_hz: 902_000_000,
        end_hz: 928_000_000,
    },
    BandAllocation {
        name: "UAT ADS-B 978",
        category: BandCategory::Aviation,
        start_hz: 977_000_000,
        end_hz: 979_000_000,
    },
    BandAllocation {
        name: "ADS-B / Mode-S",
        category: BandCategory::Aviation,
        start_hz: 1_088_000_000,
        end_hz: 1_092_000_000,
    },
    BandAllocation {
        name: "23cm Amateur",
        category: BandCategory::Amateur,
        start_hz: 1_240_000_000,
        end_hz: 1_300_000_000,
    },
    BandAllocation {
        name: "GPS L1",
        category: BandCategory::SatelliteNav,
        start_hz: 1_574_000_000,
        end_hz: 1_577_000_000,
    },
    BandAllocation {
        name: "GOES / HRPT",
        category: BandCategory::SatelliteNav,
        start_hz: 1_690_000_000,
        end_hz: 1_710_000_000,
    },
    BandAllocation {
        name: "2.4 GHz ISM",
        category: BandCategory::IsmPmr,
        start_hz: 2_400_000_000,
        end_hz: 2_483_500_000,
    },
];

pub const ITU_R3_BAND_PLAN: &[BandAllocation] = &[
    BandAllocation {
        name: "MW Broadcast",
        category: BandCategory::Broadcast,
        start_hz: 526_500,
        end_hz: 1_606_500,
    },
    BandAllocation {
        name: "40m Amateur",
        category: BandCategory::Amateur,
        start_hz: 7_000_000,
        end_hz: 7_300_000,
    },
    BandAllocation {
        name: "20m Amateur",
        category: BandCategory::Amateur,
        start_hz: 14_000_000,
        end_hz: 14_350_000,
    },
    BandAllocation {
        name: "CB Radio",
        category: BandCategory::IsmPmr,
        start_hz: 26_965_000,
        end_hz: 27_405_000,
    },
    BandAllocation {
        name: "10m Amateur",
        category: BandCategory::Amateur,
        start_hz: 28_000_000,
        end_hz: 29_700_000,
    },
    BandAllocation {
        name: "6m Amateur",
        category: BandCategory::Amateur,
        start_hz: 50_000_000,
        end_hz: 54_000_000,
    },
    BandAllocation {
        name: "FM Broadcast",
        category: BandCategory::Broadcast,
        start_hz: 87_500_000,
        end_hz: 108_000_000,
    },
    BandAllocation {
        name: "VOR / ILS Nav",
        category: BandCategory::Aviation,
        start_hz: 108_000_000,
        end_hz: 117_975_000,
    },
    BandAllocation {
        name: "Airband Voice",
        category: BandCategory::Aviation,
        start_hz: 118_000_000,
        end_hz: 137_000_000,
    },
    BandAllocation {
        name: "Weather Sat",
        category: BandCategory::SatelliteNav,
        start_hz: 137_000_000,
        end_hz: 138_000_000,
    },
    BandAllocation {
        name: "2m Amateur",
        category: BandCategory::Amateur,
        start_hz: 144_000_000,
        end_hz: 148_000_000,
    },
    BandAllocation {
        name: "Marine VHF",
        category: BandCategory::Marine,
        start_hz: 156_000_000,
        end_hz: 162_050_000,
    },
    BandAllocation {
        name: "DAB+ Band III",
        category: BandCategory::Broadcast,
        start_hz: 174_000_000,
        end_hz: 230_000_000,
    },
    BandAllocation {
        name: "Radiosondes",
        category: BandCategory::SatelliteNav,
        start_hz: 400_150_000,
        end_hz: 406_000_000,
    },
    BandAllocation {
        name: "70cm Amateur",
        category: BandCategory::Amateur,
        start_hz: 430_000_000,
        end_hz: 450_000_000,
    },
    BandAllocation {
        name: "ISM 433 MHz",
        category: BandCategory::IsmPmr,
        start_hz: 433_050_000,
        end_hz: 434_790_000,
    },
    BandAllocation {
        name: "UHF CB",
        category: BandCategory::IsmPmr,
        start_hz: 476_425_000,
        end_hz: 477_412_500,
    },
    BandAllocation {
        name: "ISM / LoRa 915-928",
        category: BandCategory::IsmPmr,
        start_hz: 915_000_000,
        end_hz: 928_000_000,
    },
    BandAllocation {
        name: "ADS-B / Mode-S",
        category: BandCategory::Aviation,
        start_hz: 1_088_000_000,
        end_hz: 1_092_000_000,
    },
    BandAllocation {
        name: "23cm Amateur",
        category: BandCategory::Amateur,
        start_hz: 1_240_000_000,
        end_hz: 1_300_000_000,
    },
    BandAllocation {
        name: "GPS L1",
        category: BandCategory::SatelliteNav,
        start_hz: 1_574_000_000,
        end_hz: 1_577_000_000,
    },
    BandAllocation {
        name: "Weather Sat LRIT/HRPT",
        category: BandCategory::SatelliteNav,
        start_hz: 1_690_000_000,
        end_hz: 1_710_000_000,
    },
    BandAllocation {
        name: "2.4 GHz ISM",
        category: BandCategory::IsmPmr,
        start_hz: 2_400_000_000,
        end_hz: 2_483_500_000,
    },
];

pub const JAPAN_BAND_PLAN: &[BandAllocation] = &[
    BandAllocation {
        name: "MW Broadcast",
        category: BandCategory::Broadcast,
        start_hz: 526_500,
        end_hz: 1_606_500,
    },
    BandAllocation {
        name: "40m Amateur",
        category: BandCategory::Amateur,
        start_hz: 7_000_000,
        end_hz: 7_200_000,
    },
    BandAllocation {
        name: "20m Amateur",
        category: BandCategory::Amateur,
        start_hz: 14_000_000,
        end_hz: 14_350_000,
    },
    BandAllocation {
        name: "6m Amateur",
        category: BandCategory::Amateur,
        start_hz: 50_000_000,
        end_hz: 54_000_000,
    },
    BandAllocation {
        name: "FM Broadcast JP",
        category: BandCategory::Broadcast,
        start_hz: 76_000_000,
        end_hz: 95_000_000,
    },
    BandAllocation {
        name: "VOR / ILS Nav",
        category: BandCategory::Aviation,
        start_hz: 108_000_000,
        end_hz: 117_975_000,
    },
    BandAllocation {
        name: "Airband Voice",
        category: BandCategory::Aviation,
        start_hz: 118_000_000,
        end_hz: 137_000_000,
    },
    BandAllocation {
        name: "Weather Sat",
        category: BandCategory::SatelliteNav,
        start_hz: 137_000_000,
        end_hz: 138_000_000,
    },
    BandAllocation {
        name: "2m Amateur",
        category: BandCategory::Amateur,
        start_hz: 144_000_000,
        end_hz: 146_000_000,
    },
    BandAllocation {
        name: "Marine VHF",
        category: BandCategory::Marine,
        start_hz: 156_000_000,
        end_hz: 162_050_000,
    },
    BandAllocation {
        name: "Digital Conv JP",
        category: BandCategory::IsmPmr,
        start_hz: 351_168_750,
        end_hz: 351_381_250,
    },
    BandAllocation {
        name: "Radiosondes",
        category: BandCategory::SatelliteNav,
        start_hz: 400_150_000,
        end_hz: 406_000_000,
    },
    BandAllocation {
        name: "Specific LP JP",
        category: BandCategory::IsmPmr,
        start_hz: 421_575_000,
        end_hz: 422_300_000,
    },
    BandAllocation {
        name: "70cm Amateur",
        category: BandCategory::Amateur,
        start_hz: 430_000_000,
        end_hz: 440_000_000,
    },
    BandAllocation {
        name: "ISM / LoRa JP920",
        category: BandCategory::IsmPmr,
        start_hz: 920_000_000,
        end_hz: 928_000_000,
    },
    BandAllocation {
        name: "ADS-B / Mode-S",
        category: BandCategory::Aviation,
        start_hz: 1_088_000_000,
        end_hz: 1_092_000_000,
    },
    BandAllocation {
        name: "23cm Amateur",
        category: BandCategory::Amateur,
        start_hz: 1_260_000_000,
        end_hz: 1_300_000_000,
    },
    BandAllocation {
        name: "GPS L1",
        category: BandCategory::SatelliteNav,
        start_hz: 1_574_000_000,
        end_hz: 1_577_000_000,
    },
    BandAllocation {
        name: "2.4 GHz ISM",
        category: BandCategory::IsmPmr,
        start_hz: 2_400_000_000,
        end_hz: 2_483_500_000,
    },
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrequencyManagerState {
    pub lists: Vec<String>,
    pub selected_list: String,
    pub bookmarks: Vec<FrequencyBookmark>,
    pub selected_index: Option<usize>,
    pub show_bookmarks_in_spectrum: bool,
    pub show_band_plan: bool,
    #[serde(default)]
    pub detected_location: String,
    #[serde(default)]
    pub detected_country_code: String,
    #[serde(default)]
    pub band_plan_region: BandPlanRegion,
    #[serde(default)]
    pub verified_sources_summary: String,
    #[serde(default)]
    pub repeaterbook_configured: bool,
    #[serde(default)]
    pub preset_schema_version: u32,
    #[serde(skip)]
    pub locating_in_progress: bool,
    #[serde(skip)]
    pub editor_open: bool,
    #[serde(skip)]
    pub editing_index: Option<usize>,
    #[serde(skip)]
    pub draft_name: String,
    #[serde(skip)]
    pub draft_freq_hz: u64,
    #[serde(skip)]
    pub draft_bw_hz: f32,
    #[serde(skip)]
    pub draft_mode: DemodMode,
}

impl Default for FrequencyManagerState {
    fn default() -> Self {
        Self {
            lists: canonical_lists(),
            selected_list: LIST_GENERAL.to_string(),
            bookmarks: vec![
                FrequencyBookmark {
                    name: "Air Emergency Guard".into(),
                    list_name: LIST_AVIATION_MARINE.into(),
                    frequency_hz: 121_500_000,
                    bandwidth_hz: 10_000.0,
                    mode: DemodMode::Am,
                    user_custom: false,
                    source: "ICAO Annex 10".into(),
                },
                FrequencyBookmark {
                    name: "Marine Ch 16 Distress".into(),
                    list_name: LIST_AVIATION_MARINE.into(),
                    frequency_hz: 156_800_000,
                    bandwidth_hz: 12_500.0,
                    mode: DemodMode::Nfm,
                    user_custom: false,
                    source: "ITU RR App 18".into(),
                },
                FrequencyBookmark {
                    name: "2m Calling FM (R1)".into(),
                    list_name: LIST_AMATEUR_RADIO.into(),
                    frequency_hz: 145_500_000,
                    bandwidth_hz: 12_500.0,
                    mode: DemodMode::Nfm,
                    user_custom: false,
                    source: "IARU R1 Bandplan".into(),
                },
                FrequencyBookmark {
                    name: "20m FT8".into(),
                    list_name: LIST_AMATEUR_RADIO.into(),
                    frequency_hz: 14_074_000,
                    bandwidth_hz: 3_000.0,
                    mode: DemodMode::Usb,
                    user_custom: false,
                    source: "IARU Bandplan".into(),
                },
                FrequencyBookmark {
                    name: "ISS Voice Downlink".into(),
                    list_name: LIST_SATELLITES.into(),
                    frequency_hz: 145_800_000,
                    bandwidth_hz: 12_500.0,
                    mode: DemodMode::Nfm,
                    user_custom: false,
                    source: "ARISS / IARU".into(),
                },
                FrequencyBookmark {
                    name: "Meteor-M N2-3/4 LRPT".into(),
                    list_name: LIST_SATELLITES.into(),
                    frequency_hz: 137_900_000,
                    bandwidth_hz: 120_000.0,
                    mode: DemodMode::Raw,
                    user_custom: false,
                    source: "WMO OSCAR".into(),
                },
                FrequencyBookmark {
                    name: "PMR446 Ch 1".into(),
                    list_name: LIST_ISM_PMR.into(),
                    frequency_hz: 446_006_250,
                    bandwidth_hz: 12_500.0,
                    mode: DemodMode::Nfm,
                    user_custom: false,
                    source: "ECC/DEC/(15)05".into(),
                },
                FrequencyBookmark {
                    name: "ADS-B 1090 MHz".into(),
                    list_name: LIST_GENERAL.into(),
                    frequency_hz: 1_090_000_000,
                    bandwidth_hz: 240_000.0,
                    mode: DemodMode::Raw,
                    user_custom: false,
                    source: "ICAO Annex 10".into(),
                },
            ],
            selected_index: None,
            show_bookmarks_in_spectrum: true,
            show_band_plan: true,
            detected_location: String::new(),
            detected_country_code: String::new(),
            band_plan_region: BandPlanRegion::ItuR1,
            verified_sources_summary: "ITU/CEPT".to_string(),
            repeaterbook_configured: false,
            preset_schema_version: 0,
            locating_in_progress: false,
            editor_open: false,
            editing_index: None,
            draft_name: String::new(),
            draft_freq_hz: 100_100_000,
            draft_bw_hz: 200_000.0,
            draft_mode: DemodMode::Wfm,
        }
    }
}

fn looks_like_satellite_bookmark(bm: &FrequencyBookmark) -> bool {
    let lower = bm.name.to_lowercase();
    let f = bm.frequency_hz;
    lower.contains("iss")
        || lower.contains("sat")
        || lower.contains("meteor")
        || lower.contains("noaa 1")
        || lower.contains("qo-100")
        || lower.contains("inmarsat")
        || lower.contains("iridium")
        || lower.contains("goes")
        || lower.contains("sonde")
        || (137_000_000..=138_000_000).contains(&f)
        || (145_800_000..=146_000_000).contains(&f)
        || (400_150_000..=406_000_000).contains(&f)
        || (435_000_000..=438_000_000).contains(&f)
        || (739_000_000..=740_500_000).contains(&f)
        || f >= 1_525_000_000
}

impl FrequencyManagerState {
    /// Upgrades legacy persisted lists (e.g. splitting `"Amateur & Sat"` into `"Amateur Radio"`
    /// and `"Satellites"`) and returns `true` when geo presets should be refreshed.
    pub fn migrate_schema(&mut self) -> bool {
        let mut canonical = canonical_lists();
        for existing in &self.lists {
            if existing != "Amateur & Sat" && !canonical.contains(existing) {
                canonical.push(existing.clone());
            }
        }
        self.lists = canonical;

        if self.selected_list == "Amateur & Sat" {
            self.selected_list = LIST_AMATEUR_RADIO.to_string();
        } else if self.selected_list != "All" && !self.lists.contains(&self.selected_list) {
            self.selected_list = LIST_GENERAL.to_string();
        }

        for bm in &mut self.bookmarks {
            if bm.list_name == "Amateur & Sat" {
                bm.list_name = if looks_like_satellite_bookmark(bm) {
                    LIST_SATELLITES.to_string()
                } else {
                    LIST_AMATEUR_RADIO.to_string()
                };
            }
        }

        self.preset_schema_version < CURRENT_PRESET_SCHEMA_VERSION
    }

    /// Replaces preconfigured (`!user_custom`) list items with localized frequencies for `geo`,
    /// preserving any custom user-saved bookmarks.
    pub fn apply_geo_location(&mut self, geo: &GeoLocationInfo) {
        let _ = self.migrate_schema();
        let custom_saved: Vec<FrequencyBookmark> = self
            .bookmarks
            .iter()
            .filter(|b| b.user_custom)
            .cloned()
            .collect();

        let mut localized = build_localized_bookmarks(geo);
        localized.extend(custom_saved);
        self.bookmarks = localized;
        self.selected_index = None;
        self.detected_location = geo.display_badge();
        self.detected_country_code = geo.country_code.trim().to_uppercase();
        self.band_plan_region = BandPlanRegion::from_geo(
            &self.detected_country_code,
            &geo.continent_code,
            geo.longitude,
        );
        self.verified_sources_summary = if geo.verified_sources.is_empty() {
            "ITU/CEPT".to_string()
        } else {
            geo.verified_sources.join(" · ")
        };
        self.repeaterbook_configured = geo.repeaterbook_configured;
        self.preset_schema_version = CURRENT_PRESET_SCHEMA_VERSION;
        self.locating_in_progress = false;
    }

    pub fn is_central_europe_region(&self) -> bool {
        matches!(
            self.detected_country_code.as_str(),
            "SK" | "CZ" | "PL" | "HU" | "SI" | "HR" | "RO" | "RS" | "BA" | "ME"
        )
    }
}
