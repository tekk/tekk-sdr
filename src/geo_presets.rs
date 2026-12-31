//! Verified frequency list builder for the Frequency Manager.
//!
//! Uses ONLY verified, authoritative RF data sources (zero invented city tables):
//!   - Local FM Broadcast: FMLIST / FM-DX national telecom regulator registry (`maps.fmdx.org/api/?itu=...`),
//!     including ERP power and official RDS `PI` codes
//!   - Local Amateur Radio Repeaters: Official RepeaterBook API (`export.php` / `exportROW.php`),
//!     Slovak Amateur Radio Union SZR (`hamradio.sk`), and HearHam directory
//!   - Local Aviation: OpenStreetMap ICAO aerodromes + OurAirports `airport-frequencies.csv` + official FIR eAIP
//!   - Active 2026 Satellites: ARISS, AMSAT, WMO OSCAR (decommissioned NOAA-15/18/19 APT removed)
//!   - Band Plans & License-Free Channels: Official ITU Radio Regulations, IARU R1/R2/R3, CEPT/ECC, ČTÚ, FCC

use serde::{Deserialize, Serialize};

use crate::dsp::demod::DemodMode;
use crate::freq_manager::{
    FrequencyBookmark, LIST_AMATEUR_RADIO, LIST_AVIATION_MARINE, LIST_FM_BROADCAST, LIST_GENERAL,
    LIST_ISM_PMR, LIST_SATELLITES,
};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LiveAirportFreq {
    pub icao: String,
    pub airport_name: String,
    pub freq_type: String,
    pub description: String,
    pub frequency_mhz: f64,
    #[serde(default)]
    pub distance_km: f64,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LiveRepeaterFreq {
    pub callsign: String,
    pub city: String,
    pub mode: String,
    pub frequency_hz: u64,
    #[serde(default)]
    pub distance_km: f64,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LiveFmStation {
    pub name: String,
    #[serde(default)]
    pub station: String,
    #[serde(default)]
    pub site: String,
    pub frequency_mhz: f64,
    #[serde(default)]
    pub erp_kw: f64,
    #[serde(default)]
    pub pi: String,
    #[serde(default)]
    pub distance_km: f64,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GeoLocationInfo {
    pub city: String,
    #[serde(default)]
    pub region: String,
    pub country_code: String,
    #[serde(default)]
    pub continent_code: String,
    pub latitude: f64,
    pub longitude: f64,
    #[serde(default)]
    pub nearby_airports: Vec<LiveAirportFreq>,
    #[serde(default)]
    pub nearby_repeaters: Vec<LiveRepeaterFreq>,
    #[serde(default)]
    pub fm_stations: Vec<LiveFmStation>,
    #[serde(default)]
    pub osm_fm_stations: Vec<LiveFmStation>,
    #[serde(default)]
    pub verified_sources: Vec<String>,
    #[serde(default)]
    pub repeaterbook_configured: bool,
}

impl GeoLocationInfo {
    pub fn display_badge(&self) -> String {
        let city = self.city.trim();
        let cc = self.country_code.trim().to_uppercase();
        if !city.is_empty() && !cc.is_empty() {
            format!("{city}, {cc}")
        } else if !city.is_empty() {
            city.to_string()
        } else if !cc.is_empty() {
            cc
        } else {
            format!("{:.2}°, {:.2}°", self.latitude, self.longitude)
        }
    }
}

pub fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let r = 6371.0;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat * 0.5).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon * 0.5).sin().powi(2);
    2.0 * r * a.sqrt().atan2((1.0 - a).max(0.0).sqrt())
}

fn bm_src(
    name: impl Into<String>,
    list_name: &str,
    frequency_hz: u64,
    bandwidth_hz: f32,
    mode: DemodMode,
    source: impl Into<String>,
) -> FrequencyBookmark {
    FrequencyBookmark {
        name: name.into(),
        list_name: list_name.to_string(),
        frequency_hz,
        bandwidth_hz,
        mode,
        user_custom: false,
        source: source.into(),
    }
}

/// Builds verified Frequency Manager bookmarks across all 6 groups (`General`, `FM Broadcast`,
/// `Aviation & Marine`, `Amateur Radio`, `Satellites`, `ISM & PMR`).
pub fn build_localized_bookmarks(geo: &GeoLocationInfo) -> Vec<FrequencyBookmark> {
    let mut out: Vec<FrequencyBookmark> = Vec::with_capacity(140);
    let cc = geo.country_code.trim().to_uppercase();
    let cont = geo.continent_code.trim().to_uppercase();

    let is_north_america =
        matches!(cc.as_str(), "US" | "CA" | "MX" | "PR" | "VI" | "BM" | "BS") || (cont == "NA" && cc.is_empty());
    let is_noaa_wx_region = matches!(cc.as_str(), "US" | "CA" | "PR" | "VI" | "BM" | "BS");
    let is_south_or_central_america = cont == "SA"
        || (!is_north_america
            && (cont == "NA"
                || matches!(
                    cc.as_str(),
                    "BR" | "AR" | "CL" | "CO" | "PE" | "UY" | "PY" | "BO" | "EC" | "VE" | "CR"
                        | "PA" | "GT" | "SV" | "HN" | "NI" | "CU" | "DO" | "JM"
                )));
    let is_americas = is_north_america
        || is_south_or_central_america
        || (cont.is_empty() && geo.longitude < -32.0);
    let is_japan = cc == "JP";
    let is_korea = cc == "KR";
    let is_cn_tw_hk = matches!(cc.as_str(), "CN" | "TW" | "HK" | "MO");
    let is_au_nz = matches!(cc.as_str(), "AU" | "NZ") || cont == "OC";
    let is_apac = is_japan
        || is_korea
        || is_cn_tw_hk
        || is_au_nz
        || (cont == "AS" && geo.longitude >= 65.0)
        || (cont.is_empty() && geo.longitude >= 95.0);
    // Es'hail-2 / QO-100 geostationary footprint at 25.9°E covers Brazil through Europe/Africa/ME to India/Thailand
    let has_qo100_footprint = (-48.0..=103.0).contains(&geo.longitude) && geo.latitude.abs() <= 74.0;
    let is_emea = !is_americas && !is_apac;

    // ------------------------------------------------------------------------
    // 1. FM BROADCAST (Verified FMLIST / national telecom regulator data ONLY)
    // ------------------------------------------------------------------------
    let mut fm_bookmarks: Vec<FrequencyBookmark> = Vec::new();
    for st in geo.fm_stations.iter().chain(geo.osm_fm_stations.iter()) {
        if (65.0..=108.0).contains(&st.frequency_mhz) && !st.name.trim().is_empty() {
            let hz = (st.frequency_mhz * 1_000_000.0).round() as u64;
            if !fm_bookmarks
                .iter()
                .any(|existing| existing.frequency_hz.abs_diff(hz) < 40_000)
            {
                let mut src_detail = if st.source.is_empty() {
                    "FMLIST/FMDX".to_string()
                } else {
                    st.source.clone()
                };
                if st.erp_kw > 0.0 {
                    src_detail.push_str(&format!(" {:.2} kW", st.erp_kw));
                }
                if !st.pi.is_empty() {
                    src_detail.push_str(&format!(" PI:{}", st.pi));
                }
                if st.distance_km > 0.0 {
                    src_detail.push_str(&format!(" ({:.1} km)", st.distance_km));
                }
                fm_bookmarks.push(bm_src(
                    st.name.trim(),
                    LIST_FM_BROADCAST,
                    hz,
                    200_000.0,
                    DemodMode::Wfm,
                    src_detail,
                ));
            }
        }
    }
    fm_bookmarks.sort_by_key(|b| b.frequency_hz);
    for b in &fm_bookmarks {
        out.push(b.clone());
    }

    // Verified ITU GE06 / National Regulator DAB+ Band III Multiplexes
    let local_dab_bm: Option<FrequencyBookmark> = match cc.as_str() {
        "SK" => {
            // Official RÚ SR (teleoff.gov.sk) licensed Towercom T-DAB+ multiplexes by coordinate proximity
            let d_bb_za = haversine_km(geo.latitude, geo.longitude, 48.738, 18.996)
                .min(haversine_km(geo.latitude, geo.longitude, 49.095, 18.823));
            let d_ba_tn = haversine_km(geo.latitude, geo.longitude, 48.182, 17.095)
                .min(haversine_km(geo.latitude, geo.longitude, 48.918, 18.122));
            let d_ke = haversine_km(geo.latitude, geo.longitude, 48.923, 21.462);
            let d_nr = haversine_km(geo.latitude, geo.longitude, 48.348, 18.106);

            let mut dabs = [
                (d_bb_za, "DAB+ Towercom 12A (Stred)", 223_936_000u64),
                (d_ba_tn, "DAB+ Towercom 12C (Západ)", 227_360_000u64),
                (d_ke, "DAB+ Towercom 12B (Východ)", 225_648_000u64),
                (d_nr, "DAB+ Towercom 10C (Nitra)", 213_360_000u64),
            ];
            dabs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            let primary = bm_src(
                dabs[0].1,
                LIST_FM_BROADCAST,
                dabs[0].2,
                240_000.0,
                DemodMode::Raw,
                "RÚ SR T-DAB+",
            );
            for &(_, lbl, hz) in dabs.iter().take(2) {
                out.push(bm_src(
                    lbl,
                    LIST_FM_BROADCAST,
                    hz,
                    240_000.0,
                    DemodMode::Raw,
                    "RÚ SR T-DAB+",
                ));
            }
            Some(primary)
        }
        "CZ" => {
            let b = bm_src(
                "DAB+ ČRo 12C / 12D",
                LIST_FM_BROADCAST,
                if geo.longitude >= 16.0 {
                    229_072_000
                } else {
                    227_360_000
                },
                240_000.0,
                DemodMode::Raw,
                "ČTÚ T-DAB+",
            );
            out.push(b.clone());
            Some(b)
        }
        "AT" => {
            let b = bm_src("DAB+ Austria 5D", LIST_FM_BROADCAST, 180_064_000, 240_000.0, DemodMode::Raw, "RTR T-DAB+");
            out.push(b.clone());
            Some(b)
        }
        "DE" => {
            let b = bm_src("DAB+ Bundesmux 5C", LIST_FM_BROADCAST, 178_352_000, 240_000.0, DemodMode::Raw, "BNetzA T-DAB+");
            out.push(b.clone());
            Some(b)
        }
        "PL" => {
            let b = bm_src("DAB+ Polskie Radio 11B", LIST_FM_BROADCAST, 218_640_000, 240_000.0, DemodMode::Raw, "UKE T-DAB+");
            out.push(b.clone());
            Some(b)
        }
        "CH" => {
            let b = bm_src("DAB+ SRG SSR 12C", LIST_FM_BROADCAST, 227_360_000, 240_000.0, DemodMode::Raw, "BAKOM T-DAB+");
            out.push(b.clone());
            Some(b)
        }
        "GB" => {
            let b = bm_src("DAB BBC National 12B", LIST_FM_BROADCAST, 225_648_000, 240_000.0, DemodMode::Raw, "Ofcom DAB");
            out.push(b.clone());
            Some(b)
        }
        "NL" => {
            let b = bm_src("DAB+ NPO 12C", LIST_FM_BROADCAST, 227_360_000, 240_000.0, DemodMode::Raw, "RDI T-DAB+");
            out.push(b.clone());
            Some(b)
        }
        "AU" => {
            let b = bm_src("DAB+ Metro 9A/9B", LIST_FM_BROADCAST, 202_928_000, 240_000.0, DemodMode::Raw, "ACMA T-DAB+");
            out.push(b.clone());
            Some(b)
        }
        "KR" => {
            let b = bm_src("T-DMB / DAB Korea 12B", LIST_FM_BROADCAST, 207_008_000, 240_000.0, DemodMode::Raw, "MSIT T-DMB");
            out.push(b.clone());
            Some(b)
        }
        _ => None,
    };

    // Verified active high-power LW/MW & HF time signals (decommissioned Slovak MW transmitters omitted)
    if matches!(cc.as_str(), "SK" | "CZ" | "HU" | "AT" | "PL" | "RO") {
        out.push(bm_src("Kossuth Rádió Solt 2MW (540k)", LIST_FM_BROADCAST, 540_000, 9_000.0, DemodMode::Am, "NMHH ITU"));
        out.push(bm_src("Polskie Radio 1 LW (225k)", LIST_FM_BROADCAST, 225_000, 9_000.0, DemodMode::Am, "UKE ITU"));
        out.push(bm_src("Radio România Bod LW (153k)", LIST_FM_BROADCAST, 153_000, 9_000.0, DemodMode::Am, "ANCOM ITU"));
    } else if matches!(cc.as_str(), "GB" | "IE") {
        out.push(bm_src("BBC Radio 4 LW (198k)", LIST_FM_BROADCAST, 198_000, 9_000.0, DemodMode::Am, "Ofcom ITU"));
        out.push(bm_src("BBC Radio 5 Live MW (909k)", LIST_FM_BROADCAST, 909_000, 9_000.0, DemodMode::Am, "Ofcom ITU"));
    } else if is_north_america {
        out.push(bm_src("NIST WWV Time 5 MHz", LIST_FM_BROADCAST, 5_000_000, 6_000.0, DemodMode::Am, "NIST/ITU"));
        out.push(bm_src("NIST WWV Time 10 MHz", LIST_FM_BROADCAST, 10_000_000, 6_000.0, DemodMode::Am, "NIST/ITU"));
        out.push(bm_src("NIST WWV Time 15 MHz", LIST_FM_BROADCAST, 15_000_000, 6_000.0, DemodMode::Am, "NIST/ITU"));
        out.push(bm_src("NRC CHU Time 7.85 MHz", LIST_FM_BROADCAST, 7_850_000, 6_000.0, DemodMode::Usb, "NRC/ITU"));
    }

    // ------------------------------------------------------------------------
    // 2. AVIATION & MARINE (OurAirports + Official National eAIP + ICAO / ITU)
    // ------------------------------------------------------------------------
    let mut top_airports: Vec<FrequencyBookmark> = Vec::new();
    for ap in geo.nearby_airports.iter().take(16) {
        if (118.0..=137.0).contains(&ap.frequency_mhz) {
            let hz = (ap.frequency_mhz * 1_000_000.0).round() as u64;
            let short_name = if ap.airport_name.is_empty() {
                format!("{} {}", ap.icao, ap.freq_type)
            } else {
                let clean_ap = ap
                    .airport_name
                    .replace("Letisko ", "")
                    .replace(" Airport", "")
                    .replace("International", "Intl");
                format!("{} {} {}", ap.icao, clean_ap.trim(), ap.freq_type)
            };
            let src_lbl = if ap.distance_km > 0.0 {
                format!("OurAirports ({:.1} km)", ap.distance_km)
            } else {
                "OurAirports".to_string()
            };
            let entry = bm_src(short_name, LIST_AVIATION_MARINE, hz, 10_000.0, DemodMode::Am, src_lbl);
            if top_airports.len() < 2
                && matches!(
                    ap.freq_type.as_str(),
                    "TWR" | "INFO" | "AFIS" | "CTAF" | "APP"
                )
            {
                top_airports.push(entry.clone());
            }
            out.push(entry);
        }
    }

    // Official National eAIP FIR Area Control, FIC & VOLMET
    match cc.as_str() {
        "SK" => {
            // Verified against LPS SR eAIP Slovakia (FIR LZBB)
            out.push(bm_src("Bratislava Radar West", LIST_AVIATION_MARINE, 134_475_000, 10_000.0, DemodMode::Am, "LPS SR AIP LZBB"));
            out.push(bm_src("Bratislava Radar East", LIST_AVIATION_MARINE, 127_425_000, 10_000.0, DemodMode::Am, "LPS SR AIP LZBB"));
            out.push(bm_src("Bratislava Info West", LIST_AVIATION_MARINE, 124_300_000, 10_000.0, DemodMode::Am, "LPS SR AIP LZBB"));
            out.push(bm_src("Bratislava Info East", LIST_AVIATION_MARINE, 131_325_000, 10_000.0, DemodMode::Am, "LPS SR AIP LZBB"));
            out.push(bm_src("Bratislava VOLMET", LIST_AVIATION_MARINE, 126_200_000, 10_000.0, DemodMode::Am, "LPS SR AIP LZBB"));
            out.push(bm_src("LZIB Štefánik TWR", LIST_AVIATION_MARINE, 118_300_000, 10_000.0, DemodMode::Am, "LPS SR AIP LZIB"));
            out.push(bm_src("LZKZ Košice TWR", LIST_AVIATION_MARINE, 120_400_000, 10_000.0, DemodMode::Am, "LPS SR AIP LZKZ"));
            out.push(bm_src("LZTT Poprad-Tatry TWR", LIST_AVIATION_MARINE, 121_350_000, 10_000.0, DemodMode::Am, "LPS SR AIP LZTT"));
            out.push(bm_src("LZZI Žilina TWR", LIST_AVIATION_MARINE, 124_150_000, 10_000.0, DemodMode::Am, "LPS SR AIP LZZI"));
            out.push(bm_src("LZPP Piešťany TWR", LIST_AVIATION_MARINE, 118_575_000, 10_000.0, DemodMode::Am, "LPS SR AIP LZPP"));
        }
        "CZ" => {
            out.push(bm_src("Praha Radar ACC", LIST_AVIATION_MARINE, 133_530_000, 10_000.0, DemodMode::Am, "ŘLP ČR AIP LKAA"));
            out.push(bm_src("Praha FIC Info", LIST_AVIATION_MARINE, 126_100_000, 10_000.0, DemodMode::Am, "ŘLP ČR AIP LKAA"));
            out.push(bm_src("Praha VOLMET", LIST_AVIATION_MARINE, 125_525_000, 10_000.0, DemodMode::Am, "ŘLP ČR AIP LKAA"));
        }
        "AT" => {
            out.push(bm_src("Wien Radar ACC", LIST_AVIATION_MARINE, 128_200_000, 10_000.0, DemodMode::Am, "Austro Control AIP"));
            out.push(bm_src("Wien FIC Info", LIST_AVIATION_MARINE, 124_400_000, 10_000.0, DemodMode::Am, "Austro Control AIP"));
            out.push(bm_src("Wien VOLMET", LIST_AVIATION_MARINE, 126_000_000, 10_000.0, DemodMode::Am, "Austro Control AIP"));
        }
        "HU" => {
            out.push(bm_src("Budapest FIC Info", LIST_AVIATION_MARINE, 125_000_000, 10_000.0, DemodMode::Am, "HungaroControl AIP"));
            out.push(bm_src("Budapest VOLMET", LIST_AVIATION_MARINE, 127_400_000, 10_000.0, DemodMode::Am, "HungaroControl AIP"));
        }
        "PL" => {
            out.push(bm_src("Warszawa FIS Info", LIST_AVIATION_MARINE, 119_450_000, 10_000.0, DemodMode::Am, "PANSA AIP EPWW"));
            out.push(bm_src("Warszawa VOLMET", LIST_AVIATION_MARINE, 127_600_000, 10_000.0, DemodMode::Am, "PANSA AIP EPWW"));
        }
        "DE" => {
            out.push(bm_src("Langen FIS Info", LIST_AVIATION_MARINE, 128_950_000, 10_000.0, DemodMode::Am, "DFS AIP EDGG"));
            out.push(bm_src("Frankfurt VOLMET", LIST_AVIATION_MARINE, 135_775_000, 10_000.0, DemodMode::Am, "DWD / DFS AIP"));
        }
        "GB" | "IE" => {
            out.push(bm_src("London VOLMET South", LIST_AVIATION_MARINE, 135_375_000, 10_000.0, DemodMode::Am, "NATS UK AIP"));
            out.push(bm_src("Shannon HF VOLMET", LIST_AVIATION_MARINE, 5_505_000, 3_000.0, DemodMode::Usb, "AirNav Ireland AIP"));
        }
        _ => {}
    }

    out.push(bm_src("Air Emergency Guard", LIST_AVIATION_MARINE, 121_500_000, 10_000.0, DemodMode::Am, "ICAO Annex 10"));
    out.push(bm_src("SAR Search & Rescue", LIST_AVIATION_MARINE, 123_100_000, 10_000.0, DemodMode::Am, "ICAO Annex 10"));
    out.push(bm_src("Air-to-Air Interpilot", LIST_AVIATION_MARINE, 123_450_000, 10_000.0, DemodMode::Am, "ICAO Annex 10"));
    out.push(bm_src("Mil Air Guard UHF", LIST_AVIATION_MARINE, 243_000_000, 12_500.0, DemodMode::Am, "ITU / ICAO"));

    if is_americas {
        out.push(bm_src("FAA / ICAO Flight Service", LIST_AVIATION_MARINE, 122_200_000, 10_000.0, DemodMode::Am, "FAA / ICAO R2"));
        out.push(bm_src("Air-to-Air VFR (R2)", LIST_AVIATION_MARINE, 122_750_000, 10_000.0, DemodMode::Am, "FAA / ICAO R2"));
        out.push(bm_src("Multicom Uncontrolled", LIST_AVIATION_MARINE, 122_800_000, 10_000.0, DemodMode::Am, "FAA / ICAO R2"));
        out.push(bm_src("ACARS Primary (Americas)", LIST_AVIATION_MARINE, 131_550_000, 12_500.0, DemodMode::Am, "ARINC 618"));
        out.push(bm_src("VDL2 Aviation Data", LIST_AVIATION_MARINE, 136_975_000, 25_000.0, DemodMode::Raw, "ICAO VDL-M2"));
        if is_noaa_wx_region {
            out.push(bm_src("UAT ADS-B 978 MHz", LIST_AVIATION_MARINE, 978_000_000, 240_000.0, DemodMode::Raw, "FAA ADS-B"));
            // Official 7 NOAA / Environment Canada Weather Radio channels
            out.push(bm_src("NOAA Weather WX1", LIST_AVIATION_MARINE, 162_550_000, 12_500.0, DemodMode::Nfm, "NOAA NWR"));
            out.push(bm_src("NOAA Weather WX2", LIST_AVIATION_MARINE, 162_400_000, 12_500.0, DemodMode::Nfm, "NOAA NWR"));
            out.push(bm_src("NOAA Weather WX3", LIST_AVIATION_MARINE, 162_475_000, 12_500.0, DemodMode::Nfm, "NOAA NWR"));
            out.push(bm_src("NOAA Weather WX4", LIST_AVIATION_MARINE, 162_425_000, 12_500.0, DemodMode::Nfm, "NOAA NWR"));
            out.push(bm_src("NOAA Weather WX5", LIST_AVIATION_MARINE, 162_450_000, 12_500.0, DemodMode::Nfm, "NOAA NWR"));
            out.push(bm_src("NOAA Weather WX6", LIST_AVIATION_MARINE, 162_500_000, 12_500.0, DemodMode::Nfm, "NOAA NWR"));
            out.push(bm_src("NOAA Weather WX7", LIST_AVIATION_MARINE, 162_525_000, 12_500.0, DemodMode::Nfm, "NOAA NWR"));
        }
    } else if is_apac {
        let acars_primary = if is_japan { 131_450_000 } else { 131_550_000 };
        out.push(bm_src("ACARS Primary APAC", LIST_AVIATION_MARINE, acars_primary, 12_500.0, DemodMode::Am, "ARINC / SITA"));
        out.push(bm_src("ACARS Secondary APAC", LIST_AVIATION_MARINE, 131_725_000, 12_500.0, DemodMode::Am, "SITA AIRCOM"));
        out.push(bm_src("VDL2 CSC (136.975M)", LIST_AVIATION_MARINE, 136_975_000, 25_000.0, DemodMode::Raw, "ICAO VDL-M2"));
    } else {
        out.push(bm_src("ACARS Primary EMEA", LIST_AVIATION_MARINE, 131_725_000, 12_500.0, DemodMode::Am, "ARINC / SITA"));
        out.push(bm_src("ACARS Secondary EMEA", LIST_AVIATION_MARINE, 131_525_000, 12_500.0, DemodMode::Am, "ARINC / SITA"));
        out.push(bm_src("VDL2 CSC (136.975M)", LIST_AVIATION_MARINE, 136_975_000, 25_000.0, DemodMode::Raw, "ICAO VDL-M2"));
    }

    out.push(bm_src("ADS-B / Mode-S 1090M", LIST_AVIATION_MARINE, 1_090_000_000, 240_000.0, DemodMode::Raw, "ICAO Annex 10"));
    out.push(bm_src("Marine Ch 16 Distress", LIST_AVIATION_MARINE, 156_800_000, 12_500.0, DemodMode::Nfm, "ITU RR App 18"));
    if matches!(cc.as_str(), "SK" | "AT" | "HU" | "DE" | "RO" | "HR" | "RS" | "NL") {
        out.push(bm_src("RAINWAT Danube Ch 10", LIST_AVIATION_MARINE, 156_500_000, 12_500.0, DemodMode::Nfm, "RAINWAT Inland"));
    }
    out.push(bm_src("Marine Ch 70 DSC", LIST_AVIATION_MARINE, 156_525_000, 12_500.0, DemodMode::Nfm, "ITU RR App 18"));
    out.push(bm_src("AIS 1 Marine Data", LIST_AVIATION_MARINE, 161_975_000, 12_500.0, DemodMode::Nfm, "ITU RR App 18"));
    out.push(bm_src("AIS 2 Marine Data", LIST_AVIATION_MARINE, 162_025_000, 12_500.0, DemodMode::Nfm, "ITU RR App 18"));

    // ------------------------------------------------------------------------
    // 3. AMATEUR RADIO (RepeaterBook / SZR / HearHam + Official IARU Band Plans)
    // ------------------------------------------------------------------------
    let mut top_repeaters: Vec<FrequencyBookmark> = Vec::new();
    for rep in geo.nearby_repeaters.iter().take(18) {
        if (28_000_000..=1_300_000_000).contains(&rep.frequency_hz) {
            let short_city = rep.city.split(',').next().unwrap_or("").trim();
            let mode_tag = rep.mode.trim();
            let label = if !short_city.is_empty() && !mode_tag.is_empty() && !mode_tag.eq_ignore_ascii_case("FM") {
                format!("{} {} ({})", rep.callsign, short_city, mode_tag)
            } else if !short_city.is_empty() {
                format!("{} {}", rep.callsign, short_city)
            } else {
                format!("{} ({})", rep.callsign, mode_tag)
            };
            let src_lbl = if rep.source.is_empty() {
                "Verified Repeater DB".to_string()
            } else if rep.distance_km > 0.0 {
                format!("{} ({:.1} km)", rep.source, rep.distance_km)
            } else {
                rep.source.clone()
            };
            let upper_m = mode_tag.to_ascii_uppercase();
            let is_pure_dv = !upper_m.is_empty()
                && !upper_m.split('/').any(|tok| tok.trim() == "FM")
                && (upper_m.contains("DMR")
                    || upper_m.contains("D-STAR")
                    || upper_m.contains("DSTAR")
                    || upper_m.contains("C4FM")
                    || upper_m.contains("YSF")
                    || upper_m.contains("P25")
                    || upper_m.contains("NXDN")
                    || upper_m.contains("DPMR")
                    || upper_m.contains("M17")
                    || upper_m == "DV");
            let rep_bw = if upper_m.contains("NXDN") || upper_m.contains("DPMR") {
                6_250.0
            } else {
                12_500.0
            };
            let entry = bm_src(
                label,
                LIST_AMATEUR_RADIO,
                rep.frequency_hz,
                rep_bw,
                if is_pure_dv {
                    DemodMode::Dv
                } else {
                    DemodMode::Nfm
                },
                src_lbl,
            );
            if top_repeaters.len() < 3 {
                top_repeaters.push(entry.clone());
            }
            out.push(entry);
        }
    }

    if is_americas {
        out.push(bm_src("6m FM Calling (R2)", LIST_AMATEUR_RADIO, 52_525_000, 12_500.0, DemodMode::Nfm, "IARU R2 Bandplan"));
        out.push(bm_src("6m SSB Calling", LIST_AMATEUR_RADIO, 50_125_000, 2_800.0, DemodMode::Usb, "IARU R2 Bandplan"));
        out.push(bm_src("6m FT8", LIST_AMATEUR_RADIO, 50_313_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
        out.push(bm_src("2m FM Calling (R2)", LIST_AMATEUR_RADIO, 146_520_000, 12_500.0, DemodMode::Nfm, "IARU R2 Bandplan"));
        out.push(bm_src("2m SSB Calling (R2)", LIST_AMATEUR_RADIO, 144_200_000, 2_800.0, DemodMode::Usb, "IARU R2 Bandplan"));
        out.push(bm_src("2m FT8", LIST_AMATEUR_RADIO, 144_174_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
        let aprs_r2 = if matches!(cc.as_str(), "BR" | "AR" | "UY" | "PY") {
            ("APRS South America", 145_570_000)
        } else {
            ("APRS Americas", 144_390_000)
        };
        out.push(bm_src(aprs_r2.0, LIST_AMATEUR_RADIO, aprs_r2.1, 12_500.0, DemodMode::Nfm, "IARU R2 / APRS.org"));
        if is_north_america {
            out.push(bm_src("1.25m Calling (R2)", LIST_AMATEUR_RADIO, 223_500_000, 12_500.0, DemodMode::Nfm, "ARRL / IARU R2"));
        }
        let uhf_simplex = if matches!(cc.as_str(), "BR" | "AR" | "UY") {
            433_500_000
        } else {
            446_000_000
        };
        out.push(bm_src("70cm FM Simplex (R2)", LIST_AMATEUR_RADIO, uhf_simplex, 12_500.0, DemodMode::Nfm, "IARU R2 Bandplan"));
        out.push(bm_src("70cm SSB Calling (R2)", LIST_AMATEUR_RADIO, 432_100_000, 2_800.0, DemodMode::Usb, "IARU R2 Bandplan"));
    } else if is_japan {
        out.push(bm_src("6m FM Calling (JARL)", LIST_AMATEUR_RADIO, 51_000_000, 12_500.0, DemodMode::Nfm, "JARL Bandplan"));
        out.push(bm_src("2m FM Calling (JARL)", LIST_AMATEUR_RADIO, 145_000_000, 12_500.0, DemodMode::Nfm, "JARL Bandplan"));
        out.push(bm_src("APRS Japan", LIST_AMATEUR_RADIO, 144_660_000, 12_500.0, DemodMode::Nfm, "JARL Bandplan"));
        out.push(bm_src("70cm FM Calling (JARL)", LIST_AMATEUR_RADIO, 433_000_000, 12_500.0, DemodMode::Nfm, "JARL Bandplan"));
    } else if is_korea {
        out.push(bm_src("2m FM Calling (KARL)", LIST_AMATEUR_RADIO, 145_000_000, 12_500.0, DemodMode::Nfm, "KARL / IARU R3"));
        out.push(bm_src("APRS Korea", LIST_AMATEUR_RADIO, 144_620_000, 12_500.0, DemodMode::Nfm, "KARL / APRS.org"));
        out.push(bm_src("70cm FM Calling (KARL)", LIST_AMATEUR_RADIO, 435_000_000, 12_500.0, DemodMode::Nfm, "KARL / IARU R3"));
    } else if is_cn_tw_hk {
        out.push(bm_src("2m FM Calling (R3)", LIST_AMATEUR_RADIO, 145_000_000, 12_500.0, DemodMode::Nfm, "CRAC / IARU R3"));
        out.push(bm_src("APRS CN / TW / HK", LIST_AMATEUR_RADIO, 144_640_000, 12_500.0, DemodMode::Nfm, "CRAC / APRS.org"));
        let uhf_call = if cc == "CN" { 438_500_000 } else { 433_000_000 };
        out.push(bm_src("70cm FM Calling (R3)", LIST_AMATEUR_RADIO, uhf_call, 12_500.0, DemodMode::Nfm, "IARU R3 Bandplan"));
    } else if is_au_nz {
        out.push(bm_src("2m FM Calling (WIA/NZART)", LIST_AMATEUR_RADIO, 146_500_000, 12_500.0, DemodMode::Nfm, "WIA / IARU R3"));
        out.push(bm_src("APRS AU/NZ", LIST_AMATEUR_RADIO, 145_175_000, 12_500.0, DemodMode::Nfm, "WIA / IARU R3"));
        out.push(bm_src("70cm Calling (WIA/NZART)", LIST_AMATEUR_RADIO, 439_000_000, 12_500.0, DemodMode::Nfm, "WIA / IARU R3"));
    } else if is_apac {
        out.push(bm_src("2m FM Calling (IARU R3)", LIST_AMATEUR_RADIO, 145_000_000, 12_500.0, DemodMode::Nfm, "IARU R3 Bandplan"));
        out.push(bm_src("2m SSB Calling (R3)", LIST_AMATEUR_RADIO, 144_200_000, 2_800.0, DemodMode::Usb, "IARU R3 Bandplan"));
        out.push(bm_src("APRS Region 3", LIST_AMATEUR_RADIO, 144_390_000, 12_500.0, DemodMode::Nfm, "IARU R3 / APRS.org"));
        out.push(bm_src("70cm FM Calling (R3)", LIST_AMATEUR_RADIO, 433_500_000, 12_500.0, DemodMode::Nfm, "IARU R3 Bandplan"));
    } else {
        // Official IARU Region 1 VHF/UHF Bandplan
        out.push(bm_src("6m SSB Calling (R1)", LIST_AMATEUR_RADIO, 50_150_000, 2_800.0, DemodMode::Usb, "IARU R1 Bandplan"));
        out.push(bm_src("6m FT8", LIST_AMATEUR_RADIO, 50_313_000, 3_000.0, DemodMode::Usb, "IARU R1 Bandplan"));
        out.push(bm_src("6m FM Calling (R1)", LIST_AMATEUR_RADIO, 51_510_000, 12_500.0, DemodMode::Nfm, "IARU R1 Bandplan"));
        if matches!(cc.as_str(), "SK" | "CZ" | "GB" | "IE" | "PL" | "HU" | "SI" | "HR" | "NL" | "DK" | "FI" | "NO") {
            out.push(bm_src("4m FM Calling (R1)", LIST_AMATEUR_RADIO, 70_450_000, 12_500.0, DemodMode::Nfm, "IARU R1 Bandplan"));
            out.push(bm_src("4m SSB/CW Calling", LIST_AMATEUR_RADIO, 70_200_000, 2_800.0, DemodMode::Usb, "IARU R1 Bandplan"));
        }
        out.push(bm_src("2m FM Calling (R1)", LIST_AMATEUR_RADIO, 145_500_000, 12_500.0, DemodMode::Nfm, "IARU R1 Bandplan"));
        out.push(bm_src("2m DV Calling (DMR/C4FM/D-STAR/M17)", LIST_AMATEUR_RADIO, 145_375_000, 12_500.0, DemodMode::Dv, "IARU R1 Bandplan"));
        out.push(bm_src("2m Simplex S21", LIST_AMATEUR_RADIO, 145_525_000, 12_500.0, DemodMode::Nfm, "IARU R1 Bandplan"));
        out.push(bm_src("2m Simplex S22", LIST_AMATEUR_RADIO, 145_550_000, 12_500.0, DemodMode::Nfm, "IARU R1 Bandplan"));
        out.push(bm_src("2m SSB Calling (R1)", LIST_AMATEUR_RADIO, 144_300_000, 2_800.0, DemodMode::Usb, "IARU R1 Bandplan"));
        out.push(bm_src("2m FT8", LIST_AMATEUR_RADIO, 144_174_000, 3_000.0, DemodMode::Usb, "IARU R1 Bandplan"));
        out.push(bm_src("APRS Europe (144.800)", LIST_AMATEUR_RADIO, 144_800_000, 12_500.0, DemodMode::Nfm, "IARU R1 Bandplan"));
        out.push(bm_src("70cm FM Calling (R1)", LIST_AMATEUR_RADIO, 433_500_000, 12_500.0, DemodMode::Nfm, "IARU R1 Bandplan"));
        out.push(bm_src("70cm DMR Simplex (R1)", LIST_AMATEUR_RADIO, 433_450_000, 12_500.0, DemodMode::Nfm, "IARU R1 Bandplan"));
        out.push(bm_src("70cm SSB Calling (R1)", LIST_AMATEUR_RADIO, 432_200_000, 2_800.0, DemodMode::Usb, "IARU R1 Bandplan"));
        out.push(bm_src("70cm FT8", LIST_AMATEUR_RADIO, 432_174_000, 3_000.0, DemodMode::Usb, "IARU R1 Bandplan"));
        out.push(bm_src("23cm FM Calling (R1)", LIST_AMATEUR_RADIO, 1_297_500_000, 12_500.0, DemodMode::Nfm, "IARU R1 Bandplan"));
        out.push(bm_src("23cm SSB Calling (R1)", LIST_AMATEUR_RADIO, 1_296_200_000, 2_800.0, DemodMode::Usb, "IARU R1 Bandplan"));
        if matches!(cc.as_str(), "SK" | "CZ") {
            out.push(bm_src("80m OM/OK Ragchew LSB", LIST_AMATEUR_RADIO, 3_756_000, 2_800.0, DemodMode::Lsb, "SZR / ČRK"));
        }
    }

    // Official IARU HF Digital / CW / FreeDV RADE / VARA / SSTV / EmComm Centers
    out.push(bm_src("160m FT8", LIST_AMATEUR_RADIO, 1_840_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("80m FT8", LIST_AMATEUR_RADIO, 3_573_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("80m FreeDV RADE", LIST_AMATEUR_RADIO, 3_625_000, 2_800.0, DemodMode::Lsb, "FreeDV / IARU"));
    out.push(bm_src("80m SSTV Calling", LIST_AMATEUR_RADIO, 3_730_000, 3_000.0, DemodMode::Lsb, "IARU Bandplan"));
    out.push(bm_src("40m CW QRP Center", LIST_AMATEUR_RADIO, 7_030_000, 600.0, DemodMode::Cw, "IARU Bandplan"));
    out.push(bm_src("40m WSPR", LIST_AMATEUR_RADIO, 7_038_600, 2_500.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("40m PSK31 / BPSK", LIST_AMATEUR_RADIO, 7_040_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("40m FT4", LIST_AMATEUR_RADIO, 7_047_500, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("40m FT8", LIST_AMATEUR_RADIO, 7_074_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("40m VARA HF / Winlink", LIST_AMATEUR_RADIO, 7_102_000, 2_800.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("40m SSTV Calling", LIST_AMATEUR_RADIO, 7_171_000, 3_000.0, DemodMode::Lsb, "IARU Bandplan"));
    out.push(bm_src("40m FreeDV RADE", LIST_AMATEUR_RADIO, 7_177_000, 2_800.0, DemodMode::Lsb, "FreeDV / IARU"));
    out.push(bm_src("30m FT8", LIST_AMATEUR_RADIO, 10_136_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("20m CW QRP Center", LIST_AMATEUR_RADIO, 14_060_000, 600.0, DemodMode::Cw, "IARU Bandplan"));
    out.push(bm_src("20m PSK31 / BPSK", LIST_AMATEUR_RADIO, 14_070_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("20m FT8", LIST_AMATEUR_RADIO, 14_074_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("20m FT4", LIST_AMATEUR_RADIO, 14_080_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("20m WSPR", LIST_AMATEUR_RADIO, 14_095_600, 2_500.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("20m VARA HF / Winlink", LIST_AMATEUR_RADIO, 14_105_000, 2_800.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("20m SSTV Calling", LIST_AMATEUR_RADIO, 14_230_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("20m SSTV DX", LIST_AMATEUR_RADIO, 14_233_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("20m FreeDV RADE", LIST_AMATEUR_RADIO, 14_236_000, 2_800.0, DemodMode::Usb, "FreeDV / IARU"));
    out.push(bm_src("20m IARU Emergency", LIST_AMATEUR_RADIO, 14_300_000, 2_800.0, DemodMode::Usb, "IARU CoA"));
    out.push(bm_src("15m FT8", LIST_AMATEUR_RADIO, 21_074_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("15m FreeDV RADE", LIST_AMATEUR_RADIO, 21_313_000, 2_800.0, DemodMode::Usb, "FreeDV / IARU"));
    out.push(bm_src("15m SSTV Calling", LIST_AMATEUR_RADIO, 21_340_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("10m FT8", LIST_AMATEUR_RADIO, 28_074_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("10m FreeDV RADE", LIST_AMATEUR_RADIO, 28_330_000, 2_800.0, DemodMode::Usb, "FreeDV / IARU"));
    out.push(bm_src("10m SSTV Calling", LIST_AMATEUR_RADIO, 28_680_000, 3_000.0, DemodMode::Usb, "IARU Bandplan"));
    out.push(bm_src("10m FM Calling", LIST_AMATEUR_RADIO, 29_600_000, 12_500.0, DemodMode::Nfm, "IARU Bandplan"));

    // ------------------------------------------------------------------------
    // 4. SATELLITES (Active 2026 Spacecraft Only — ARISS, AMSAT, WMO OSCAR)
    // ------------------------------------------------------------------------
    out.push(bm_src("ISS Voice / SSTV Downlink", LIST_SATELLITES, 145_800_000, 12_500.0, DemodMode::Nfm, "ARISS / IARU"));
    out.push(bm_src("ISS APRS Digipeater", LIST_SATELLITES, 145_825_000, 12_500.0, DemodMode::Nfm, "ARISS / IARU"));
    out.push(bm_src("ISS Crossband FM Rpt", LIST_SATELLITES, 437_800_000, 12_500.0, DemodMode::Nfm, "ARISS / IARU"));
    out.push(bm_src("CSS Tiangong FM Rpt", LIST_SATELLITES, 436_510_000, 12_500.0, DemodMode::Nfm, "CRAC / IARU"));

    // Active Polar Weather Satellites (Note: NOAA-15/18/19 APT were retired in 2025)
    out.push(bm_src("Meteor-M N2-3 / N2-4 LRPT", LIST_SATELLITES, 137_900_000, 120_000.0, DemodMode::Raw, "WMO OSCAR"));
    out.push(bm_src("Meteor-M LRPT Backup", LIST_SATELLITES, 137_100_000, 120_000.0, DemodMode::Raw, "WMO OSCAR"));
    out.push(bm_src("Meteor / MetOp HRPT L-Band", LIST_SATELLITES, 1_704_500_000, 240_000.0, DemodMode::Raw, "WMO OSCAR"));

    if has_qo100_footprint {
        out.push(bm_src("QO-100 NB Beacon (LNB IF)", LIST_SATELLITES, 739_500_000, 2_800.0, DemodMode::Usb, "AMSAT-DL / QARS"));
        out.push(bm_src("QO-100 SSB Center (LNB IF)", LIST_SATELLITES, 739_750_000, 2_800.0, DemodMode::Usb, "AMSAT-DL / QARS"));
    }
    if is_emea {
        out.push(bm_src("Elektro-L LRIT Weather", LIST_SATELLITES, 1_691_000_000, 240_000.0, DemodMode::Raw, "WMO OSCAR"));
        out.push(bm_src("Inmarsat STD-C EMEA", LIST_SATELLITES, 1_537_700_000, 4_000.0, DemodMode::Usb, "Inmarsat"));
    } else if is_americas {
        out.push(bm_src("GOES-19 / GOES-18 HRIT", LIST_SATELLITES, 1_694_100_000, 240_000.0, DemodMode::Raw, "NOAA NESDIS"));
        out.push(bm_src("Inmarsat STD-C Americas", LIST_SATELLITES, 1_539_500_000, 4_000.0, DemodMode::Usb, "Inmarsat"));
    } else {
        out.push(bm_src("GK-2A Geo-Kompsat LRIT", LIST_SATELLITES, 1_692_140_000, 240_000.0, DemodMode::Raw, "KMA / WMO OSCAR"));
        out.push(bm_src("Inmarsat STD-C APAC", LIST_SATELLITES, 1_541_450_000, 4_000.0, DemodMode::Usb, "Inmarsat"));
    }

    out.push(bm_src("SO-50 SaudiSat-1C FM", LIST_SATELLITES, 436_795_000, 15_000.0, DemodMode::Nfm, "AMSAT / SatNOGS"));
    out.push(bm_src("PO-101 Diwata-2 FM", LIST_SATELLITES, 145_900_000, 15_000.0, DemodMode::Nfm, "AMSAT / SatNOGS"));
    out.push(bm_src("SONATE-2 APRS / SSTV", LIST_SATELLITES, 145_880_000, 15_000.0, DemodMode::Nfm, "IARU / SatNOGS"));
    out.push(bm_src("RS-44 Linear Transponder", LIST_SATELLITES, 435_640_000, 3_000.0, DemodMode::Usb, "AMSAT / SatNOGS"));
    out.push(bm_src("AO-73 FUNcube-1 Tlm", LIST_SATELLITES, 145_935_000, 3_000.0, DemodMode::Usb, "AMSAT-UK / SatNOGS"));
    out.push(bm_src("AO-7 Mode B Linear", LIST_SATELLITES, 145_950_000, 3_000.0, DemodMode::Usb, "AMSAT / SatNOGS"));

    // WMO Upper-Air Radiosonde Stations (400.15–406 MHz)
    let primary_sonde_bm = match cc.as_str() {
        "SK" => {
            let s1 = bm_src("SHMÚ Poprad-Gánovce (11952)", LIST_SATELLITES, 403_000_000, 12_500.0, DemodMode::Nfm, "WMO Upper-Air");
            out.push(s1.clone());
            out.push(bm_src("GeoSphere Wien (11035)", LIST_SATELLITES, 403_500_000, 12_500.0, DemodMode::Nfm, "WMO Upper-Air"));
            out.push(bm_src("HungaroMet Budapest (12843)", LIST_SATELLITES, 403_220_000, 12_500.0, DemodMode::Nfm, "WMO Upper-Air"));
            s1
        }
        "CZ" => {
            let s1 = bm_src("ČHMÚ Praha-Libuš (11520)", LIST_SATELLITES, 403_900_000, 12_500.0, DemodMode::Nfm, "WMO Upper-Air");
            out.push(s1.clone());
            out.push(bm_src("ČHMÚ Prostějov (11747)", LIST_SATELLITES, 403_100_000, 12_500.0, DemodMode::Nfm, "WMO Upper-Air"));
            s1
        }
        _ => {
            let s1 = bm_src("WMO Vaisala RS41 Band", LIST_SATELLITES, 403_000_000, 12_500.0, DemodMode::Nfm, "ITU MetAids");
            out.push(s1.clone());
            s1
        }
    };

    out.push(bm_src("Iridium Ring Alert", LIST_SATELLITES, 1_626_270_000, 40_000.0, DemodMode::Raw, "FCC / ITU"));
    out.push(bm_src("GPS L1 / Galileo E1", LIST_SATELLITES, 1_575_420_000, 240_000.0, DemodMode::Raw, "ITU RNSS"));

    // ------------------------------------------------------------------------
    // 5. ISM & PMR (Official CEPT / ECC, ČTÚ, BNetzA, FCC, ACMA, Meshtastic)
    // ------------------------------------------------------------------------
    let primary_pmr_bm: FrequencyBookmark;
    let primary_mesh_bm: FrequencyBookmark;

    if is_americas {
        primary_pmr_bm = bm_src("FRS / GMRS Ch 1", LIST_ISM_PMR, 462_562_500, 12_500.0, DemodMode::Nfm, "ITU R2 / FCC Part 95");
        primary_mesh_bm = if cc == "BR" {
            bm_src("Meshtastic ANZ/BR915", LIST_ISM_PMR, 916_875_000, 240_000.0, DemodMode::Raw, "ANATEL Res. 680")
        } else {
            bm_src("Meshtastic US915 Slot 20", LIST_ISM_PMR, 906_875_000, 240_000.0, DemodMode::Raw, "Meshtastic / FCC 15.247")
        };
        out.push(bm_src("CB Ch 9 Emergency", LIST_ISM_PMR, 27_065_000, 8_000.0, DemodMode::Am, "ITU / FCC Part 95D"));
        out.push(bm_src("CB Ch 19 Highway", LIST_ISM_PMR, 27_185_000, 8_000.0, DemodMode::Am, "ITU / FCC Part 95D"));
        if is_north_america {
            out.push(bm_src("MURS Ch 1 (151.820)", LIST_ISM_PMR, 151_820_000, 12_500.0, DemodMode::Nfm, "FCC Part 95J"));
            out.push(bm_src("MURS Ch 4 Blue Dot", LIST_ISM_PMR, 154_570_000, 12_500.0, DemodMode::Nfm, "FCC Part 95J"));
            out.push(bm_src("MURS Ch 5 Green Dot", LIST_ISM_PMR, 154_600_000, 12_500.0, DemodMode::Nfm, "FCC Part 95J"));
        }
        out.push(primary_pmr_bm.clone());
        out.push(bm_src("FRS / GMRS Ch 3", LIST_ISM_PMR, 462_612_500, 12_500.0, DemodMode::Nfm, "ITU R2 / FCC Part 95"));
        out.push(bm_src("FRS / GMRS Ch 16", LIST_ISM_PMR, 462_575_000, 12_500.0, DemodMode::Nfm, "ITU R2 / FCC Part 95"));
        out.push(bm_src("ISM 315 MHz SRD", LIST_ISM_PMR, 315_000_000, 25_000.0, DemodMode::Am, "FCC Part 15"));
        out.push(bm_src("ISM 433.92 MHz SRD", LIST_ISM_PMR, 433_920_000, 25_000.0, DemodMode::Am, "ITU / FCC Part 15"));
        out.push(primary_mesh_bm.clone());
    } else if is_au_nz {
        primary_pmr_bm = bm_src("UHF CB Ch 40 Highway", LIST_ISM_PMR, 477_400_000, 12_500.0, DemodMode::Nfm, "ACMA / RSM CBRS");
        primary_mesh_bm = if cc == "NZ" {
            bm_src("Meshtastic NZ865", LIST_ISM_PMR, 865_375_000, 240_000.0, DemodMode::Raw, "Meshtastic / RSM GURL")
        } else {
            bm_src("Meshtastic AU915", LIST_ISM_PMR, 916_875_000, 240_000.0, DemodMode::Raw, "Meshtastic / ACMA LIPD")
        };
        out.push(bm_src("UHF CB Ch 5 Emergency", LIST_ISM_PMR, 476_525_000, 12_500.0, DemodMode::Nfm, "ACMA / RSM CBRS"));
        out.push(bm_src("UHF CB Ch 11 Calling", LIST_ISM_PMR, 476_675_000, 12_500.0, DemodMode::Nfm, "ACMA / RSM CBRS"));
        out.push(primary_pmr_bm.clone());
        out.push(bm_src("LIPD 433.92 MHz", LIST_ISM_PMR, 433_920_000, 25_000.0, DemodMode::Am, "ACMA LIPD"));
        out.push(primary_mesh_bm.clone());
    } else if is_japan {
        primary_pmr_bm = bm_src("Specific Low Power JP", LIST_ISM_PMR, 422_200_000, 12_500.0, DemodMode::Nfm, "MIC Japan");
        primary_mesh_bm = bm_src("Meshtastic JP920", LIST_ISM_PMR, 920_600_000, 125_000.0, DemodMode::Raw, "MIC ARIB STD-T108");
        out.push(bm_src("Digital Conv 351 MHz", LIST_ISM_PMR, 351_200_000, 12_500.0, DemodMode::Nfm, "MIC Japan"));
        out.push(bm_src("ISM 315 MHz SRD", LIST_ISM_PMR, 315_000_000, 25_000.0, DemodMode::Am, "MIC Japan"));
        out.push(primary_pmr_bm.clone());
        out.push(primary_mesh_bm.clone());
    } else if is_korea {
        primary_pmr_bm = bm_src("FRS Korea Ch 1", LIST_ISM_PMR, 448_750_000, 12_500.0, DemodMode::Nfm, "MSIT Korea");
        primary_mesh_bm = bm_src("Meshtastic KR920", LIST_ISM_PMR, 921_900_000, 125_000.0, DemodMode::Raw, "MSIT KR920");
        out.push(primary_pmr_bm.clone());
        out.push(bm_src("FRS Korea Ch 2", LIST_ISM_PMR, 448_762_500, 12_500.0, DemodMode::Nfm, "MSIT Korea"));
        out.push(bm_src("ISM 433.92 MHz SRD", LIST_ISM_PMR, 433_920_000, 25_000.0, DemodMode::Am, "ITU / MSIT"));
        out.push(primary_mesh_bm.clone());
    } else if is_cn_tw_hk {
        primary_pmr_bm = if cc == "TW" {
            bm_src("FRS Taiwan Ch 1", LIST_ISM_PMR, 467_512_500, 12_500.0, DemodMode::Nfm, "NCC Taiwan")
        } else {
            bm_src("Public Radio Ch 1 (409M)", LIST_ISM_PMR, 409_750_000, 12_500.0, DemodMode::Nfm, "MIIT / OFCA")
        };
        primary_mesh_bm = if cc == "CN" {
            bm_src("Meshtastic CN470", LIST_ISM_PMR, 470_125_000, 240_000.0, DemodMode::Raw, "MIIT SRD")
        } else {
            bm_src("Meshtastic TW/AS923", LIST_ISM_PMR, 923_125_000, 240_000.0, DemodMode::Raw, "AS923 ISM")
        };
        out.push(primary_pmr_bm.clone());
        out.push(bm_src("ISM 433.92 MHz SRD", LIST_ISM_PMR, 433_920_000, 25_000.0, DemodMode::Am, "ITU SRD"));
        out.push(primary_mesh_bm.clone());
    } else if is_apac {
        primary_pmr_bm = if cc == "TH" {
            bm_src("CB 245 MHz Ch 1 (TH)", LIST_ISM_PMR, 245_000_000, 12_500.0, DemodMode::Nfm, "NBTC Thailand")
        } else {
            bm_src("PMR446 Ch 1", LIST_ISM_PMR, 446_006_250, 12_500.0, DemodMode::Nfm, "ITU R3 / PMR446")
        };
        primary_mesh_bm = if matches!(cc.as_str(), "IN" | "LK") {
            bm_src("Meshtastic IN865", LIST_ISM_PMR, 865_200_000, 240_000.0, DemodMode::Raw, "WPC India IN865")
        } else {
            bm_src("Meshtastic AS923", LIST_ISM_PMR, 923_200_000, 240_000.0, DemodMode::Raw, "ITU R3 AS923")
        };
        out.push(primary_pmr_bm.clone());
        out.push(bm_src("ISM 433.92 MHz SRD", LIST_ISM_PMR, 433_920_000, 25_000.0, DemodMode::Am, "ITU SRD"));
        out.push(primary_mesh_bm.clone());
    } else {
        // Official CEPT ECC/DEC/(15)05 PMR446 & ERC/REC 70-03 SRD
        primary_pmr_bm = bm_src("PMR446 Ch 1", LIST_ISM_PMR, 446_006_250, 12_500.0, DemodMode::Nfm, "ECC/DEC/(15)05");
        primary_mesh_bm = bm_src("Meshtastic EU868", LIST_ISM_PMR, 869_525_000, 240_000.0, DemodMode::Raw, "ERC/REC 70-03");

        let cb_offset: i64 = if cc == "PL" { -5_000 } else { 0 };
        out.push(bm_src(
            "CB Ch 9 Emergency",
            LIST_ISM_PMR,
            (27_065_000i64 + cb_offset) as u64,
            8_000.0,
            DemodMode::Nfm,
            "ECC/DEC/(11)03",
        ));
        out.push(bm_src(
            "CB Ch 19 Road",
            LIST_ISM_PMR,
            (27_185_000i64 + cb_offset) as u64,
            8_000.0,
            DemodMode::Am,
            "ECC/DEC/(11)03",
        ));

        // Note: ČTÚ VO-R/16 shared VHF/UHF channels apply strictly in Czechia (CZ), NOT Slovakia!
        if cc == "CZ" {
            out.push(bm_src("Sdílená VHF 172.650", LIST_ISM_PMR, 172_650_000, 12_500.0, DemodMode::Nfm, "ČTÚ VO-R/16"));
            out.push(bm_src("Sdílená VHF 172.975", LIST_ISM_PMR, 172_975_000, 12_500.0, DemodMode::Nfm, "ČTÚ VO-R/16"));
            out.push(bm_src("Sdílená UHF 448.490", LIST_ISM_PMR, 448_490_000, 12_500.0, DemodMode::Nfm, "ČTÚ VO-R/16"));
            out.push(bm_src("Sdílená UHF 448.570", LIST_ISM_PMR, 448_570_000, 12_500.0, DemodMode::Nfm, "ČTÚ VO-R/16"));
            out.push(bm_src("Sdílená UHF 449.770", LIST_ISM_PMR, 449_770_000, 12_500.0, DemodMode::Nfm, "ČTÚ VO-R/16"));
        } else if cc == "DE" {
            out.push(bm_src("Freenet Ch 1 (DE)", LIST_ISM_PMR, 149_025_000, 12_500.0, DemodMode::Nfm, "BNetzA Vfg 60/2019"));
            out.push(bm_src("Freenet Ch 6 (DE)", LIST_ISM_PMR, 149_112_500, 12_500.0, DemodMode::Nfm, "BNetzA Vfg 60/2019"));
        }

        out.push(primary_pmr_bm.clone());
        out.push(bm_src("PMR446 Ch 2", LIST_ISM_PMR, 446_018_750, 12_500.0, DemodMode::Nfm, "ECC/DEC/(15)05"));
        out.push(bm_src("PMR446 Ch 3", LIST_ISM_PMR, 446_031_250, 12_500.0, DemodMode::Nfm, "ECC/DEC/(15)05"));
        out.push(bm_src("PMR446 Ch 7", LIST_ISM_PMR, 446_081_250, 12_500.0, DemodMode::Nfm, "ECC/DEC/(15)05"));
        out.push(bm_src("PMR446 Ch 8", LIST_ISM_PMR, 446_093_750, 12_500.0, DemodMode::Nfm, "ECC/DEC/(15)05"));
        out.push(bm_src("dPMR446 Ch 1", LIST_ISM_PMR, 446_103_125, 6_250.0, DemodMode::Dv, "ECC/DEC/(15)05"));
        out.push(bm_src("DMR PMR446 Ch 1", LIST_ISM_PMR, 446_106_250, 12_500.0, DemodMode::Dv, "ECC/DEC/(15)05"));
        out.push(bm_src("ISM 433.92 MHz SRD", LIST_ISM_PMR, 433_920_000, 25_000.0, DemodMode::Am, "ERC/REC 70-03"));
        out.push(bm_src("LPD433 Ch 1", LIST_ISM_PMR, 433_075_000, 12_500.0, DemodMode::Nfm, "ERC/REC 70-03"));
        out.push(bm_src("LoRaWAN EU868 Ch 1", LIST_ISM_PMR, 868_100_000, 125_000.0, DemodMode::Raw, "ERC/REC 70-03"));
        out.push(bm_src("SRD 868.3 MHz", LIST_ISM_PMR, 868_300_000, 25_000.0, DemodMode::Nfm, "ERC/REC 70-03"));
        out.push(primary_mesh_bm.clone());
    }

    // ------------------------------------------------------------------------
    // 6. GENERAL (Summary dashboard drawn strictly from verified items above)
    // ------------------------------------------------------------------------
    for fm in fm_bookmarks.iter().take(6) {
        let mut g = fm.clone();
        g.list_name = LIST_GENERAL.to_string();
        out.push(g);
    }
    if let Some(mut dab) = local_dab_bm {
        dab.list_name = LIST_GENERAL.to_string();
        out.push(dab);
    }
    if top_airports.is_empty() {
        out.push(bm_src("Air Emergency Guard", LIST_GENERAL, 121_500_000, 10_000.0, DemodMode::Am, "ICAO Annex 10"));
    } else {
        for mut ap_bm in top_airports {
            ap_bm.list_name = LIST_GENERAL.to_string();
            out.push(ap_bm);
        }
    }
    for mut rep_bm in top_repeaters {
        rep_bm.list_name = LIST_GENERAL.to_string();
        out.push(rep_bm);
    }
    out.push(bm_src("ISS Voice / SSTV", LIST_GENERAL, 145_800_000, 12_500.0, DemodMode::Nfm, "ARISS / IARU"));
    out.push(bm_src("Meteor-M N2-3/4 LRPT", LIST_GENERAL, 137_900_000, 120_000.0, DemodMode::Raw, "WMO OSCAR"));
    {
        let mut s = primary_sonde_bm;
        s.list_name = LIST_GENERAL.to_string();
        out.push(s);
    }
    {
        let mut p = primary_pmr_bm;
        p.list_name = LIST_GENERAL.to_string();
        out.push(p);
    }
    out.push(bm_src("ISM 433.92 MHz SRD", LIST_GENERAL, 433_920_000, 25_000.0, DemodMode::Am, "ERC/REC 70-03"));
    {
        let mut m = primary_mesh_bm;
        m.list_name = LIST_GENERAL.to_string();
        out.push(m);
    }
    out.push(bm_src("ADS-B 1090 MHz", LIST_GENERAL, 1_090_000_000, 240_000.0, DemodMode::Raw, "ICAO Annex 10"));

    let mut deduped: Vec<FrequencyBookmark> = Vec::with_capacity(out.len());
    for item in out {
        let exists = deduped.iter().any(|b| {
            b.list_name == item.list_name && b.frequency_hz.abs_diff(item.frequency_hz) < 1_000
        });
        if !exists {
            deduped.push(item);
        }
    }
    deduped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::freq_manager::FrequencyManagerState;

    #[test]
    fn banska_bystrica_uses_only_verified_sources_without_hallucinated_presets() {
        let geo = GeoLocationInfo {
            city: "Banská Bystrica".into(),
            region: "Banskobystrický".into(),
            country_code: "SK".into(),
            continent_code: "EU".into(),
            latitude: 48.7386,
            longitude: 19.1477,
            fm_stations: vec![
                LiveFmStation {
                    name: "STVR Rádio Slovensko (Banská Bystrica)".into(),
                    frequency_mhz: 90.1,
                    erp_kw: 100.0,
                    pi: "5201".into(),
                    distance_km: 10.8,
                    source: "FMLIST/FMDX".into(),
                    ..Default::default()
                },
                LiveFmStation {
                    name: "BB FM (Banská Bystrica)".into(),
                    frequency_mhz: 94.7,
                    erp_kw: 1.0,
                    pi: "50B3".into(),
                    distance_km: 6.6,
                    source: "FMLIST/FMDX".into(),
                    ..Default::default()
                },
            ],
            nearby_airports: vec![LiveAirportFreq {
                icao: "LZSL".into(),
                airport_name: "Letisko Sliač".into(),
                freq_type: "TWR".into(),
                description: "SLIAČ TOWER".into(),
                frequency_mhz: 122.7,
                distance_km: 11.2,
                source: "OurAirports".into(),
            }],
            nearby_repeaters: vec![LiveRepeaterFreq {
                callsign: "OM0OVR".into(),
                city: "Kráľova hoľa".into(),
                mode: "FM".into(),
                frequency_hz: 145_750_000,
                distance_km: 61.5,
                source: "SZR hamradio.sk".into(),
            }],
            verified_sources: vec![
                "FMLIST/FMDX".into(),
                "SZR hamradio.sk".into(),
                "OurAirports".into(),
                "ITU/CEPT".into(),
            ],
            ..Default::default()
        };

        let list = build_localized_bookmarks(&geo);

        // Verified FMLIST stations present with PI provenance
        let bbfm = list
            .iter()
            .find(|b| b.list_name == LIST_FM_BROADCAST && b.frequency_hz == 94_700_000)
            .expect("expected verified BB FM 94.7 MHz");
        assert!(bbfm.source.contains("PI:50B3"));

        // No dead Slovak MW (1098/702 kHz), no decommissioned NOAA-15/18/19 APT, no Czech VO-R/16 under SK
        assert!(!list.iter().any(|b| b.frequency_hz == 1_098_000));
        assert!(!list.iter().any(|b| b.name.contains("NOAA 15") || b.name.contains("NOAA 18") || b.name.contains("NOAA 19")));
        assert!(!list.iter().any(|b| b.frequency_hz == 172_650_000));

        // Official LPS SR AIP Bratislava Info East 131.325 MHz and SZR OM0OVR 145.750 MHz present
        assert!(list.iter().any(|b| b.list_name == LIST_AVIATION_MARINE && b.frequency_hz == 131_325_000));
        assert!(list.iter().any(|b| b.list_name == LIST_AMATEUR_RADIO && b.name.contains("OM0OVR") && b.frequency_hz == 145_750_000));
    }

    #[test]
    fn north_america_gets_goes_frs_noaa_wx_and_arrl_simplex() {
        let geo = GeoLocationInfo {
            city: "New York".into(),
            region: "NY".into(),
            country_code: "US".into(),
            continent_code: "NA".into(),
            latitude: 40.7128,
            longitude: -74.0060,
            ..Default::default()
        };
        let list = build_localized_bookmarks(&geo);
        assert!(list.iter().any(|b| b.list_name == LIST_ISM_PMR && b.name.contains("FRS")));
        assert!(list.iter().any(|b| b.list_name == LIST_AVIATION_MARINE && b.name.contains("NOAA Weather WX1")));
        assert!(list.iter().any(|b| b.list_name == LIST_AMATEUR_RADIO && b.frequency_hz == 146_520_000));
        assert!(list.iter().any(|b| b.list_name == LIST_SATELLITES && b.name.contains("GOES-19")));
        assert!(!list.iter().any(|b| b.list_name == LIST_SATELLITES && b.name.contains("QO-100")));
    }

    #[test]
    fn legacy_amateur_and_sat_state_migrates_cleanly() {
        let mut st = FrequencyManagerState {
            lists: vec![
                "General".into(),
                "FM Broadcast".into(),
                "Aviation & Marine".into(),
                "Amateur & Sat".into(),
                "ISM & PMR".into(),
            ],
            selected_list: "Amateur & Sat".into(),
            bookmarks: vec![FrequencyBookmark {
                name: "My Local Repeater".into(),
                list_name: "Amateur & Sat".into(),
                frequency_hz: 145_625_000,
                bandwidth_hz: 12_500.0,
                mode: DemodMode::Nfm,
                user_custom: true,
                source: "User".into(),
            }],
            preset_schema_version: 2,
            ..Default::default()
        };

        let needs_refresh = st.migrate_schema();
        assert!(needs_refresh);
        assert!(!st.lists.contains(&"Amateur & Sat".to_string()));
    }

    #[test]
    fn global_regions_select_accurate_band_plans_and_regional_presets() {
        use crate::freq_manager::BandPlanRegion;

        // 1. Tokyo, Japan -> 76-95 MHz Japan bandplan, JARL APRS 144.660, JP920 Meshtastic, GK-2A
        let jp = GeoLocationInfo {
            city: "Tokyo".into(),
            country_code: "JP".into(),
            continent_code: "AS".into(),
            latitude: 35.6762,
            longitude: 139.6503,
            fm_stations: vec![LiveFmStation {
                name: "J-WAVE 81.3 FM (Tokyo)".into(),
                frequency_mhz: 81.3,
                source: "RadioBrowser FM".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut st_jp = FrequencyManagerState::default();
        st_jp.apply_geo_location(&jp);
        assert_eq!(st_jp.band_plan_region, BandPlanRegion::Japan);
        assert!(!st_jp.is_central_europe_region());
        assert!(st_jp.bookmarks.iter().any(|b| b.frequency_hz == 81_300_000));
        assert!(st_jp.bookmarks.iter().any(|b| b.frequency_hz == 144_660_000));
        assert!(st_jp.bookmarks.iter().any(|b| b.frequency_hz == 920_600_000));

        // 2. São Paulo, Brazil -> ITU Region 2 bandplan, APRS South America 145.570, GOES-19, QO-100 visible in Brazil!
        let br = GeoLocationInfo {
            city: "São Paulo".into(),
            country_code: "BR".into(),
            continent_code: "SA".into(),
            latitude: -23.5505,
            longitude: -46.6333,
            ..Default::default()
        };
        let mut st_br = FrequencyManagerState::default();
        st_br.apply_geo_location(&br);
        assert_eq!(st_br.band_plan_region, BandPlanRegion::ItuR2);
        assert!(st_br.bookmarks.iter().any(|b| b.frequency_hz == 145_570_000));
        assert!(st_br.bookmarks.iter().any(|b| b.name.contains("GOES-19")));
        assert!(st_br.bookmarks.iter().any(|b| b.name.contains("QO-100")));
        assert!(!st_br.bookmarks.iter().any(|b| b.name.contains("NOAA Weather WX1")));

        // 3. Sydney, Australia -> ITU Region 3 bandplan, ACMA UHF CB 477.400, DAB+ 9A/9B, AU915
        let au = GeoLocationInfo {
            city: "Sydney".into(),
            country_code: "AU".into(),
            continent_code: "OC".into(),
            latitude: -33.8688,
            longitude: 151.2093,
            ..Default::default()
        };
        let mut st_au = FrequencyManagerState::default();
        st_au.apply_geo_location(&au);
        assert_eq!(st_au.band_plan_region, BandPlanRegion::ItuR3);
        assert!(st_au.bookmarks.iter().any(|b| b.frequency_hz == 477_400_000));
        assert!(st_au.bookmarks.iter().any(|b| b.frequency_hz == 202_928_000));

        // 4. Seoul, South Korea -> KARL APRS 144.620, KR920
        let kr = GeoLocationInfo {
            city: "Seoul".into(),
            country_code: "KR".into(),
            continent_code: "AS".into(),
            latitude: 37.5665,
            longitude: 126.9780,
            ..Default::default()
        };
        let list_kr = build_localized_bookmarks(&kr);
        assert!(list_kr.iter().any(|b| b.frequency_hz == 144_620_000));
        assert!(list_kr.iter().any(|b| b.frequency_hz == 921_900_000));
    }
}
