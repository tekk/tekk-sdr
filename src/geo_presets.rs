//! Approximate-location frequency list synthesizer for the Frequency Manager.
//! Combines browser IP/timezone geolocation, live nearby airport ATC frequencies (Overpass + OurAirports),
//! live nearby amateur radio repeaters, OSM FM transmitters, a coordinate-indexed metro hub table,
//! hemisphere/longitude satellite footprints, regional weather radiosondes, and ITU/national band
//! allocations across 6 groups:
//!   1. `General`
//!   2. `FM Broadcast`
//!   3. `Aviation & Marine`
//!   4. `Amateur Radio`
//!   5. `Satellites`
//!   6. `ISM & PMR`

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
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LiveFmStation {
    pub name: String,
    pub frequency_mhz: f64,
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
    pub osm_fm_stations: Vec<LiveFmStation>,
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

struct MetroHub {
    _city_tag: &'static str,
    lat: f64,
    lon: f64,
    radius_km: f64,
    /// `(Station Name, Frequency Hz)`
    fm_stations: &'static [(&'static str, u64)],
    /// `(Label, Target List, Frequency Hz, Bandwidth Hz, Mode)`
    local_extras: &'static [(&'static str, &'static str, u64, f32, DemodMode)],
}

const METRO_HUBS: &[MetroHub] = &[
    // ---------------- SLOVAKIA ----------------
    MetroHub {
        _city_tag: "BB",
        lat: 48.7386,
        lon: 19.1477,
        radius_km: 58.0,
        fm_stations: &[
            ("Rádio Vlna (Suchá hora)", 87_700_000),
            ("Rádio Rock (BB)", 88_400_000),
            ("Rádio Regina Stred (Brezno)", 88_800_000),
            ("Rádio Slovensko (Suchá hora)", 90_100_000),
            ("Rádio Frontinus / Viva (BB)", 91_100_000),
            ("Rádio Beta (Zvolen/BB)", 92_400_000),
            ("Rádio Lumen (BB)", 93_300_000),
            ("Rádio Patria / Devín (ZV)", 94_700_000),
            ("Rádio Best FM (BB)", 95_600_000),
            ("Rádio Expres (Laskomer)", 96_500_000),
            ("Europa 2 (Suchá hora)", 97_600_000),
            ("Detské rádio (Laskomer)", 98_700_000),
            ("Rádio Lumen (Zvolen)", 99_700_000),
            ("Rádio Regina Stred (Suchá hora)", 101_500_000),
            ("Rádio Devín (Laskomer)", 102_000_000),
            ("BB FM Rádio (Banská Bystrica)", 103_600_000),
            ("Fun Rádio (Suchá hora)", 104_000_000),
            ("Rádio_FM (Laskomer)", 105_400_000),
            ("Rádio Melody (Suchá hora)", 106_000_000),
            ("Rádio Šport / Rock (BB)", 107_000_000),
        ],
        local_extras: &[
            ("DAB+ Stred 12A (Suchá hora)", LIST_FM_BROADCAST, 223_936_000, 240_000.0, DemodMode::Raw),
            ("OM0OUB Sitno 2m", LIST_AMATEUR_RADIO, 145_650_000, 12_500.0, DemodMode::Nfm),
            ("OM0OUH Kráľova hoľa 2m", LIST_AMATEUR_RADIO, 145_725_000, 12_500.0, DemodMode::Nfm),
            ("OM0ODC Chopok 70cm", LIST_AMATEUR_RADIO, 439_200_000, 12_500.0, DemodMode::Nfm),
            ("OM0OVA Krížna 2m", LIST_AMATEUR_RADIO, 145_600_000, 12_500.0, DemodMode::Nfm),
            ("LZSL Sliač Tower", LIST_AVIATION_MARINE, 122_900_000, 10_000.0, DemodMode::Am),
            ("LZOC Očová Info", LIST_AVIATION_MARINE, 123_600_000, 10_000.0, DemodMode::Am),
            ("LZPR Prievidza Info", LIST_AVIATION_MARINE, 122_600_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "BA",
        lat: 48.1486,
        lon: 17.1077,
        radius_km: 55.0,
        fm_stations: &[
            ("Rádio_FM (Kamzík)", 89_300_000),
            ("Ö1 (Kahlenberg Wien)", 92_000_000),
            ("Rádio Lumen (Bratislava)", 93_800_000),
            ("Fun Rádio (Kamzík)", 94_300_000),
            ("Rádio Slovensko (Kamzík)", 96_600_000),
            ("Rádio The End / Rock (BA)", 97_200_000),
            ("Rádio Viva (Bratislava)", 98_900_000),
            ("Rádio Regina Západ (Kamzík)", 99_300_000),
            ("Hitradio Ö3 (Kahlenberg)", 99_900_000),
            ("Rádio Šport / Best FM (BA)", 101_100_000),
            ("Rádio Vlna (Kamzík)", 101_800_000),
            ("FM4 Austria (Kahlenberg)", 103_800_000),
            ("Rádio Devín (Kamzík)", 104_400_000),
            ("Europa 2 (Kamzík)", 104_800_000),
            ("Kronehit (Hainburg)", 105_800_000),
            ("Rádio Melody (Kamzík)", 106_600_000),
            ("Rádio Expres (Kamzík)", 107_600_000),
        ],
        local_extras: &[
            ("DAB+ Bratislava 12C", LIST_FM_BROADCAST, 227_360_000, 240_000.0, DemodMode::Raw),
            ("DAB+ Wien 5D", LIST_FM_BROADCAST, 180_064_000, 240_000.0, DemodMode::Raw),
            ("OM0OUA Kamzík 2m", LIST_AMATEUR_RADIO, 145_750_000, 12_500.0, DemodMode::Nfm),
            ("OM0OAA Bratislava 70cm", LIST_AMATEUR_RADIO, 439_100_000, 12_500.0, DemodMode::Nfm),
            ("LZIB Štefánik TWR", LIST_AVIATION_MARINE, 118_300_000, 10_000.0, DemodMode::Am),
            ("LZIB Štefánik ATIS", LIST_AVIATION_MARINE, 128_650_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "KE",
        lat: 48.7164,
        lon: 21.2611,
        radius_km: 62.0,
        fm_stations: &[
            ("Fun Rádio (Dubník)", 87_700_000),
            ("Rádio Košice", 91_700_000),
            ("Rádio Lumen (Košice)", 94_800_000),
            ("Rádio Slovensko (Dubník)", 96_600_000),
            ("Rádio Patria (Dubník)", 98_600_000),
            ("Rádio Regina Východ (Dubník)", 100_300_000),
            ("Rádio Vlna (Košice)", 101_300_000),
            ("Europa 2 (Košice)", 102_000_000),
            ("Rádio_FM (Makovica)", 103_200_000),
            ("Rádio Melody (Košice)", 104_500_000),
            ("Rádio Expres (Košice)", 106_200_000),
            ("Rádio Devín (Dubník)", 107_300_000),
        ],
        local_extras: &[
            ("DAB+ Východ 12B (Dubník)", LIST_FM_BROADCAST, 225_648_000, 240_000.0, DemodMode::Raw),
            ("OM0OUD Kojšovská hoľa 2m", LIST_AMATEUR_RADIO, 145_675_000, 12_500.0, DemodMode::Nfm),
            ("OM0OKE Košice 70cm", LIST_AMATEUR_RADIO, 438_750_000, 12_500.0, DemodMode::Nfm),
            ("LZKZ Košice Tower", LIST_AVIATION_MARINE, 120_400_000, 10_000.0, DemodMode::Am),
            ("LZKZ Košice ATIS", LIST_AVIATION_MARINE, 132_925_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "ZA",
        lat: 49.2231,
        lon: 18.7394,
        radius_km: 50.0,
        fm_stations: &[
            ("Rádio Frontinus (Žilina)", 92_700_000),
            ("Rádio Vlna (Krížava)", 94_500_000),
            ("Rádio Sever / Melody (ZA)", 96_200_000),
            ("Rádio Devín (Krížava)", 97_200_000),
            ("Fun Rádio (Krížava)", 99_200_000),
            ("Rádio Regina Stred (Krížava)", 100_100_000),
            ("Rádio_FM (Krížava)", 102_800_000),
            ("Rádio Slovensko (Krížava)", 103_500_000),
            ("Rádio Lumen (Žilina)", 104_600_000),
            ("Rádio Expres (Žilina)", 106_500_000),
            ("Europa 2 (Žilina)", 106_900_000),
        ],
        local_extras: &[
            ("DAB+ Žilina 12A (Krížava)", LIST_FM_BROADCAST, 223_936_000, 240_000.0, DemodMode::Raw),
            ("OM0OUM Veľká Lúka 2m", LIST_AMATEUR_RADIO, 145_775_000, 12_500.0, DemodMode::Nfm),
            ("LZZI Žilina Info", LIST_AVIATION_MARINE, 124_150_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "TN",
        lat: 48.8945,
        lon: 18.0444,
        radius_km: 44.0,
        fm_stations: &[
            ("Rádio_FM (Nad oborou)", 89_100_000),
            ("Rádio Slovensko (Javorina)", 90_800_000),
            ("Rádio Vlna (Nad oborou)", 95_900_000),
            ("Rádio Devín (Nad oborou)", 97_800_000),
            ("Rádio Regina Západ (Javorina)", 100_700_000),
            ("Rádio Expres (Trenčín)", 102_500_000),
            ("Europa 2 (Nad oborou)", 105_500_000),
        ],
        local_extras: &[
            ("DAB+ Trenčín 12C", LIST_FM_BROADCAST, 227_360_000, 240_000.0, DemodMode::Raw),
            ("OM0OUT Veľká Javorina 2m", LIST_AMATEUR_RADIO, 145_700_000, 12_500.0, DemodMode::Nfm),
            ("LZTN Trenčín Info", LIST_AVIATION_MARINE, 123_500_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "NR",
        lat: 48.3061,
        lon: 18.0764,
        radius_km: 48.0,
        fm_stations: &[
            ("Rádio Melody (Zobor)", 88_800_000),
            ("Rádio Slovensko (Zobor)", 91_200_000),
            ("Rádio Vlna (Nitra)", 93_600_000),
            ("Europa 2 (Zobor)", 95_200_000),
            ("Rádio Devín (Zobor)", 96_000_000),
            ("Rádio Expres (Nitra)", 99_200_000),
            ("Fun Rádio (Javorina)", 100_700_000),
            ("Rádio Regina Západ (Zobor)", 102_200_000),
            ("Rádio Lumen (Nitra)", 105_900_000),
        ],
        local_extras: &[
            ("DAB+ Nitra 10C (Zobor)", LIST_FM_BROADCAST, 213_360_000, 240_000.0, DemodMode::Raw),
            ("LZNI Nitra Info", LIST_AVIATION_MARINE, 123_400_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "PP",
        lat: 49.0511,
        lon: 20.2979,
        radius_km: 54.0,
        fm_stations: &[
            ("Rádio Vlna (Poprad)", 90_600_000),
            ("Rádio Devín (Kráľova hoľa)", 94_200_000),
            ("Rádio Regina Stred (KH)", 96_900_000),
            ("Rádio Tatras Intl", 94_900_000),
            ("Fun Rádio (Poprad)", 99_500_000),
            ("Europa 2 (Poprad)", 100_900_000),
            ("Rádio Expres (Poprad)", 102_500_000),
            ("Rádio_FM (Kráľova hoľa)", 104_300_000),
            ("Rádio Slovensko (KH)", 106_600_000),
        ],
        local_extras: &[
            ("OM0OUH Kráľova hoľa 2m", LIST_AMATEUR_RADIO, 145_725_000, 12_500.0, DemodMode::Nfm),
            ("LZTT Poprad-Tatry TWR", LIST_AVIATION_MARINE, 121_350_000, 10_000.0, DemodMode::Am),
        ],
    },
    // ---------------- CENTRAL & WESTERN EUROPE ----------------
    MetroHub {
        _city_tag: "PRG",
        lat: 50.0755,
        lon: 14.4378,
        radius_km: 75.0,
        fm_stations: &[
            ("Evropa 2 (Praha)", 88_200_000),
            ("Country Radio (Praha)", 89_500_000),
            ("Expres FM (Praha)", 90_300_000),
            ("Rádio Kiss (Praha)", 98_100_000),
            ("ČRo Plus (Žižkov)", 92_600_000),
            ("Blaník Praha", 95_000_000),
            ("ČRo Radiožurnál (Žižkov)", 94_600_000),
            ("Rádio Impuls (Žižkov)", 96_600_000),
            ("Hitrádio City 93.7", 93_700_000),
            ("Radio Beat (Praha)", 95_300_000),
            ("Frekvence 1 (Žižkov)", 102_500_000),
            ("ČRo Vltava (Žižkov)", 105_000_000),
        ],
        local_extras: &[
            ("DAB+ ČRo Praha 12C", LIST_FM_BROADCAST, 227_360_000, 240_000.0, DemodMode::Raw),
            ("OK0C Praha Cukrák 2m", LIST_AMATEUR_RADIO, 145_700_000, 12_500.0, DemodMode::Nfm),
            ("LKPR Ruzyně Tower", LIST_AVIATION_MARINE, 118_100_000, 10_000.0, DemodMode::Am),
            ("LKPR Ruzyně ATIS", LIST_AVIATION_MARINE, 122_150_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "BRQ",
        lat: 49.1951,
        lon: 16.6068,
        radius_km: 65.0,
        fm_stations: &[
            ("Rádio Kiss (Hády)", 88_300_000),
            ("ČRo Brno (Kojál)", 106_500_000),
            ("Rádio Impuls (Kojál)", 87_600_000),
            ("ČRo Radiožurnál (Kojál)", 95_100_000),
            ("ČRo Vltava (Kojál)", 102_000_000),
            ("Frekvence 1 (Kojál)", 104_500_000),
            ("Evropa 2 (Brno)", 105_500_000),
            ("Rádio Krokodýl", 103_000_000),
        ],
        local_extras: &[
            ("DAB+ ČRo Morava 12D", LIST_FM_BROADCAST, 229_072_000, 240_000.0, DemodMode::Raw),
            ("LKTB Brno-Tuřany TWR", LIST_AVIATION_MARINE, 119_600_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "VIE",
        lat: 48.2082,
        lon: 16.3738,
        radius_km: 60.0,
        fm_stations: &[
            ("88.6 Wien", 88_600_000),
            ("Radio Wien (Kahlenberg)", 89_900_000),
            ("Ö1 (Kahlenberg)", 92_000_000),
            ("Radio Arabella (Wien)", 92_900_000),
            ("Orange 94.0", 94_000_000),
            ("Radio NÖ (Kahlenberg)", 97_900_000),
            ("Radio Maria AT", 99_500_000),
            ("Hitradio Ö3 (Kahlenberg)", 99_900_000),
            ("Radio Energy Wien", 104_200_000),
            ("FM4 (Kahlenberg)", 103_800_000),
            ("Kronehit (Kahlenberg)", 105_800_000),
        ],
        local_extras: &[
            ("DAB+ Austria 5D", LIST_FM_BROADCAST, 180_064_000, 240_000.0, DemodMode::Raw),
            ("OE1XUU Kahlenberg 2m", LIST_AMATEUR_RADIO, 145_787_500, 12_500.0, DemodMode::Nfm),
            ("LOWW Schwechat TWR", LIST_AVIATION_MARINE, 119_400_000, 10_000.0, DemodMode::Am),
            ("LOWW Schwechat ATIS", LIST_AVIATION_MARINE, 122_955_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "BUD",
        lat: 47.4979,
        lon: 19.0402,
        radius_km: 75.0,
        fm_stations: &[
            ("Jazzy Rádió Budapest", 90_900_000),
            ("Klubrádió / Spirit", 92_900_000),
            ("Petőfi Rádió (Széchenyi)", 94_800_000),
            ("Sláger FM Budapest", 95_800_000),
            ("Rádió 1 (Budapest)", 96_400_000),
            (" Dankó Rádió", 98_600_000),
            ("Retro Rádió (Budapest)", 103_300_000),
            ("Bartók Rádió (Budapest)", 105_300_000),
            ("Kossuth Rádió (Budapest)", 107_800_000),
        ],
        local_extras: &[
            ("HG5RVA Budapest 2m", LIST_AMATEUR_RADIO, 145_725_000, 12_500.0, DemodMode::Nfm),
            ("LHBP Ferihegy TWR", LIST_AVIATION_MARINE, 118_100_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "WAW",
        lat: 52.2297,
        lon: 21.0122,
        radius_km: 80.0,
        fm_stations: &[
            ("Jedynka PR1 (Warszawa)", 92_400_000),
            ("RMF FM (Warszawa)", 91_000_000),
            ("Antyradio Warszawa", 94_000_000),
            ("TOK FM Warszawa", 97_700_000),
            ("PR Trójka", 98_800_000),
            ("Radio Eska Warszawa", 105_600_000),
            ("Radio ZET Warszawa", 107_500_000),
        ],
        local_extras: &[
            ("DAB+ Polskie Radio 11B", LIST_FM_BROADCAST, 218_640_000, 240_000.0, DemodMode::Raw),
            ("EPWA Okęcie Tower", LIST_AVIATION_MARINE, 118_300_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "KRK",
        lat: 50.0647,
        lon: 19.9450,
        radius_km: 68.0,
        fm_stations: &[
            ("PR Jedynka (Chorągwica)", 89_400_000),
            ("RMF FM (Chorągwica)", 96_000_000),
            ("PR Trójka (Kraków)", 99_400_000),
            ("Radio Kraków", 101_600_000),
            ("Radio ZET (Chorągwica)", 104_100_000),
        ],
        local_extras: &[
            ("EPKK Balice Tower", LIST_AVIATION_MARINE, 123_250_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "BER",
        lat: 52.5200,
        lon: 13.4050,
        radius_km: 80.0,
        fm_stations: &[
            ("rbb 88.8 (Alex)", 88_800_000),
            ("Deutschlandfunk Kultur", 89_600_000),
            ("Berliner Rundfunk", 91_400_000),
            ("rbb Kultur", 92_400_000),
            ("rs2 Berlin", 94_300_000),
            ("radioeins (rbb)", 95_800_000),
            ("Deutschlandfunk", 97_700_000),
            ("98.8 KISS FM", 98_800_000),
            ("FluxFM Berlin", 100_600_000),
            ("rbb Fritz", 102_600_000),
            ("104.6 RTL (Berlin)", 104_600_000),
            ("Spreeradio", 105_500_000),
        ],
        local_extras: &[
            ("DAB+ Bundesmux 5C", LIST_FM_BROADCAST, 178_352_000, 240_000.0, DemodMode::Raw),
            ("DB0SP Berlin 2m", LIST_AMATEUR_RADIO, 145_600_000, 12_500.0, DemodMode::Nfm),
            ("EDDB BER Tower N", LIST_AVIATION_MARINE, 124_525_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "MUC",
        lat: 48.1351,
        lon: 11.5820,
        radius_km: 75.0,
        fm_stations: &[
            ("Bayern 2 (Ismaning)", 88_400_000),
            ("BR-Klassik", 103_200_000),
            ("Bayern 1 (Ismaning)", 91_300_000),
            ("95.5 Charivari", 95_500_000),
            ("Radio Gong 96.3", 96_300_000),
            ("Bayern 3", 97_300_000),
            ("Antenne Bayern", 101_300_000),
            ("Energy München", 93_300_000),
            ("BR24 Info", 90_000_000),
        ],
        local_extras: &[
            ("DAB+ Bayern 11D", LIST_FM_BROADCAST, 222_064_000, 240_000.0, DemodMode::Raw),
            ("DB0ZU Zugspitze 2m", LIST_AMATEUR_RADIO, 145_725_000, 12_500.0, DemodMode::Nfm),
            ("EDDM Munich Tower", LIST_AVIATION_MARINE, 118_705_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "FRA",
        lat: 50.1109,
        lon: 8.6821,
        radius_km: 75.0,
        fm_stations: &[
            ("hr3 (Großer Feldberg)", 89_300_000),
            ("hr1 (Großer Feldberg)", 94_400_000),
            ("hr2-kultur", 96_700_000),
            ("YOU FM Frankfurt", 90_400_000),
            ("planet radio", 100_200_000),
            ("hr4 Rhein-Main", 102_500_000),
            ("hr-iNFO", 103_900_000),
            ("HIT RADIO FFH", 105_900_000),
        ],
        local_extras: &[
            ("DAB+ Bundesmux 5C", LIST_FM_BROADCAST, 178_352_000, 240_000.0, DemodMode::Raw),
            ("DB0FT Feldberg 2m", LIST_AMATEUR_RADIO, 145_650_000, 12_500.0, DemodMode::Nfm),
            ("EDDF Frankfurt TWR", LIST_AVIATION_MARINE, 119_905_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "ZRH",
        lat: 47.3769,
        lon: 8.5417,
        radius_km: 65.0,
        fm_stations: &[
            ("Radio Zürisee", 90_100_000),
            ("Radio 1 Zürich", 93_600_000),
            ("SRF 1 (Uetliberg)", 94_600_000),
            ("SRF 2 Kultur", 97_500_000),
            ("Energy Zürich", 100_900_000),
            ("Radio 24 (Uetliberg)", 102_800_000),
            ("SRF 3 (Uetliberg)", 105_800_000),
        ],
        local_extras: &[
            ("DAB+ Swiss SRG 12C", LIST_FM_BROADCAST, 227_360_000, 240_000.0, DemodMode::Raw),
            ("LSZH Zürich Tower", LIST_AVIATION_MARINE, 118_100_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "LON",
        lat: 51.5074,
        lon: -0.1278,
        radius_km: 85.0,
        fm_stations: &[
            ("BBC Radio 2 (Wrotham)", 89_100_000),
            ("BBC Radio 3", 91_300_000),
            ("BBC Radio 4", 93_500_000),
            ("BBC Radio London", 94_900_000),
            ("Capital London", 95_800_000),
            ("LBC London", 97_300_000),
            ("BBC Radio 1", 98_800_000),
            ("Kiss FM London", 100_000_000),
            ("Classic FM", 100_900_000),
            ("Magic Radio", 105_400_000),
            ("Heart London", 106_200_000),
        ],
        local_extras: &[
            ("DAB BBC National 12B", LIST_FM_BROADCAST, 225_648_000, 240_000.0, DemodMode::Raw),
            ("EGLL Heathrow Tower", LIST_AVIATION_MARINE, 118_500_000, 10_000.0, DemodMode::Am),
            ("EGLL Heathrow ATIS", LIST_AVIATION_MARINE, 128_075_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "PAR",
        lat: 48.8566,
        lon: 2.3522,
        radius_km: 80.0,
        fm_stations: &[
            ("France Inter (Tour Eiffel)", 87_800_000),
            ("FIP Paris", 105_100_000),
            ("France Musique", 91_700_000),
            ("France Culture", 93_500_000),
            ("Skyrock Paris", 96_000_000),
            ("NRJ Paris", 100_300_000),
            ("Fun Radio Paris", 101_900_000),
            ("RTL Paris", 104_300_000),
            ("Europe 1 Paris", 104_700_000),
            ("franceinfo", 105_500_000),
        ],
        local_extras: &[
            ("LFPG CDG Tower", LIST_AVIATION_MARINE, 119_250_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "AMS",
        lat: 52.3676,
        lon: 4.9041,
        radius_km: 75.0,
        fm_stations: &[
            ("NPO Radio 1", 98_900_000),
            ("NPO Radio 2", 92_600_000),
            ("NPO 3FM", 96_800_000),
            ("Qmusic NL", 100_700_000),
            ("Sky Radio 101.2", 101_200_000),
            ("Radio 538", 102_100_000),
        ],
        local_extras: &[
            ("DAB+ NPO 12C", LIST_FM_BROADCAST, 227_360_000, 240_000.0, DemodMode::Raw),
            ("EHAM Schiphol TWR", LIST_AVIATION_MARINE, 119_225_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "MAD",
        lat: 40.4168,
        lon: -3.7038,
        radius_km: 80.0,
        fm_stations: &[
            ("RNE Radio Nacional", 88_200_000),
            ("RNE Radio 3", 93_200_000),
            ("LOS40 Madrid", 93_900_000),
            ("Cadena Dial", 91_700_000),
            ("Cadena SER Madrid", 105_400_000),
            ("COPE Madrid", 106_300_000),
        ],
        local_extras: &[
            ("LEMD Barajas TWR", LIST_AVIATION_MARINE, 118_075_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "ROM",
        lat: 41.9028,
        lon: 12.4964,
        radius_km: 80.0,
        fm_stations: &[
            ("Rai Radio 1 Roma", 89_700_000),
            ("Rai Radio 2 Roma", 91_700_000),
            ("Rai Radio 3 Roma", 93_700_000),
            ("RDS Roma", 103_000_000),
            ("RTL 102.5 Roma", 102_500_000),
            ("Radio Deejay Roma", 101_000_000),
        ],
        local_extras: &[
            ("LIRF Fiumicino TWR", LIST_AVIATION_MARINE, 118_700_000, 10_000.0, DemodMode::Am),
        ],
    },
    // ---------------- NORTH AMERICA ----------------
    MetroHub {
        _city_tag: "NYC",
        lat: 40.7128,
        lon: -74.0060,
        radius_km: 95.0,
        fm_stations: &[
            ("WBGO Jazz 88 (NYC)", 88_300_000),
            ("WFUV 90.7 Fordham", 90_700_000),
            ("WNYC-FM Public Radio", 93_900_000),
            ("WQHT Hot 97", 97_100_000),
            ("WBLS 107.5", 107_500_000),
            ("WHTZ Z100 (Empire State)", 100_300_000),
            ("WCBS-FM 101.1", 101_100_000),
            ("WFAN-FM Sports 101.9", 101_900_000),
            ("WKTU 103.5", 103_500_000),
            ("WAXQ Q104.3", 104_300_000),
            ("WWPR Power 105.1", 105_100_000),
            ("WLTW 106.7 Lite FM", 106_700_000),
            ("WINS 1010 News (AM)", 1_010_000),
        ],
        local_extras: &[
            ("KJFK Kennedy Tower", LIST_AVIATION_MARINE, 119_100_000, 10_000.0, DemodMode::Am),
            ("KLGA LaGuardia Tower", LIST_AVIATION_MARINE, 118_700_000, 10_000.0, DemodMode::Am),
            ("KEWR Newark Tower", LIST_AVIATION_MARINE, 118_300_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "CHI",
        lat: 41.8781,
        lon: -87.6298,
        radius_km: 95.0,
        fm_stations: &[
            ("WBEZ 91.5 NPR Chicago", 91_500_000),
            ("WXRT 93.1 Chicago", 93_100_000),
            ("WFMT 98.7 Classical", 98_700_000),
            ("WTMX 101.9 The Mix", 101_900_000),
            ("WKSC 103.5 Kiss FM", 103_500_000),
            ("WBBM-FM B96", 96_300_000),
            ("WGN 720 Chicago (AM)", 720_000),
        ],
        local_extras: &[
            ("KORD O'Hare Tower", LIST_AVIATION_MARINE, 120_750_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "YYZ",
        lat: 43.6532,
        lon: -79.3832,
        radius_km: 90.0,
        fm_stations: &[
            ("CJRT JAZZ.FM91", 91_100_000),
            ("CBL-FM CBC Music", 94_100_000),
            ("CBLA-FM CBC Radio One", 99_100_000),
            ("CHUM-FM 104.5 Toronto", 104_500_000),
            ("CILQ Q107 Toronto", 107_100_000),
        ],
        local_extras: &[
            ("CYYZ Pearson Tower", LIST_AVIATION_MARINE, 118_700_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "SFO",
        lat: 37.7749,
        lon: -122.4194,
        radius_km: 95.0,
        fm_stations: &[
            ("KQED-FM (Sutro Tower)", 88_500_000),
            ("KDFC Classical 90.3", 90_300_000),
            ("KALW San Francisco", 91_700_000),
            ("KYLD Wild 94.9", 94_900_000),
            ("KRZZ 93.3 La Raza", 93_300_000),
            ("KOIT 96.5", 96_500_000),
            ("KLLC Alice 97.3", 97_300_000),
            ("KISQ 98.1 The Breeze", 98_100_000),
            ("KMVQ 99.7 Now", 99_700_000),
            ("KMEL 106.1", 106_100_000),
            ("KCBS 740 News (AM)", 740_000),
        ],
        local_extras: &[
            ("KSFO San Francisco TWR", LIST_AVIATION_MARINE, 120_500_000, 10_000.0, DemodMode::Am),
            ("W6CX Mt Diablo 2m", LIST_AMATEUR_RADIO, 147_060_000, 12_500.0, DemodMode::Nfm),
        ],
    },
    MetroHub {
        _city_tag: "LAX",
        lat: 34.0522,
        lon: -118.2437,
        radius_km: 100.0,
        fm_stations: &[
            ("KCRW 89.9 Santa Monica", 89_900_000),
            ("KUSC Classical", 91_500_000),
            ("KCBS-FM Jack FM", 93_100_000),
            ("KPWR Power 106", 105_900_000),
            ("KROQ 106.7", 106_700_000),
            ("KRTH K-Earth 101", 101_100_000),
            ("KIIS-FM (Mt. Wilson)", 102_700_000),
            ("KOST 103.5", 103_500_000),
            ("KBIG 104.3 MYfm", 104_300_000),
            ("KFI 640 News (AM)", 640_000),
        ],
        local_extras: &[
            ("KLAX Los Angeles TWR", LIST_AVIATION_MARINE, 133_900_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "SEA",
        lat: 47.6062,
        lon: -122.3321,
        radius_km: 90.0,
        fm_stations: &[
            ("KNKX 88.5 Jazz/NPR", 88_500_000),
            ("KEXP 90.3 Seattle", 90_300_000),
            ("KUOW 94.9 Public Radio", 94_900_000),
            ("KING-FM Classical", 98_100_000),
            ("KISW 99.9 The Rock", 99_900_000),
            ("KZOK 102.5 Classic Rock", 102_500_000),
        ],
        local_extras: &[
            ("KSEA Sea-Tac Tower", LIST_AVIATION_MARINE, 119_900_000, 10_000.0, DemodMode::Am),
        ],
    },
    // ---------------- ASIA-PACIFIC ----------------
    MetroHub {
        _city_tag: "TYO",
        lat: 35.6762,
        lon: 139.6503,
        radius_km: 95.0,
        fm_stations: &[
            ("NACK5 Saitama/Tokyo", 79_500_000),
            ("TOKYO FM (Tokyo Tower)", 80_000_000),
            ("J-WAVE (Skytree)", 81_300_000),
            ("NHK-FM Tokyo", 82_500_000),
            ("Fm yokohama 84.7", 84_700_000),
            ("InterFM897", 89_700_000),
            ("TBS Radio Wide-FM", 90_500_000),
            ("Bunka Hoso QR Wide-FM", 91_600_000),
            ("Nippon Broadcasting", 93_000_000),
            ("NHK Radio 1 Tokyo (AM)", 594_000),
        ],
        local_extras: &[
            ("RJTT Haneda Tower", LIST_AVIATION_MARINE, 118_100_000, 10_000.0, DemodMode::Am),
        ],
    },
    MetroHub {
        _city_tag: "SYD",
        lat: -33.8688,
        lon: 151.2093,
        radius_km: 90.0,
        fm_stations: &[
            ("ABC NewsRadio Sydney", 630_000),
            ("ABC Classic Sydney", 92_900_000),
            ("smoothfm 95.3", 95_300_000),
            ("Nova 96.9 Sydney", 96_900_000),
            ("WSFM 101.7", 101_700_000),
            ("2DAY FM 104.1", 104_100_000),
            ("Triple M Sydney", 104_900_000),
            ("triple j Sydney", 105_700_000),
            ("KIIS 1065", 106_500_000),
        ],
        local_extras: &[
            ("DAB+ Sydney 9B", LIST_FM_BROADCAST, 204_640_000, 240_000.0, DemodMode::Raw),
            ("YSSY Sydney Tower", LIST_AVIATION_MARINE, 120_500_000, 10_000.0, DemodMode::Am),
        ],
    },
];

pub fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let r = 6371.0;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat * 0.5).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon * 0.5).sin().powi(2);
    2.0 * r * a.sqrt().atan2((1.0 - a).max(0.0).sqrt())
}

fn bm(
    name: impl Into<String>,
    list_name: &str,
    frequency_hz: u64,
    bandwidth_hz: f32,
    mode: DemodMode,
) -> FrequencyBookmark {
    FrequencyBookmark {
        name: name.into(),
        list_name: list_name.to_string(),
        frequency_hz,
        bandwidth_hz,
        mode,
        user_custom: false,
    }
}

/// Synthesizes localized Frequency Manager bookmarks across all 6 groups (`General`, `FM Broadcast`,
/// `Aviation & Marine`, `Amateur Radio`, `Satellites`, `ISM & PMR`) tailored to the visitor's city,
/// country, hemisphere, and ITU region.
pub fn build_localized_bookmarks(geo: &GeoLocationInfo) -> Vec<FrequencyBookmark> {
    let mut out: Vec<FrequencyBookmark> = Vec::with_capacity(140);
    let cc = geo.country_code.trim().to_uppercase();
    let cont = geo.continent_code.trim().to_uppercase();
    let city_short = if geo.city.trim().is_empty() {
        cc.as_str()
    } else {
        geo.city.trim()
    };

    let is_north_america = matches!(cc.as_str(), "US" | "CA" | "MX") || cont == "NA";
    let is_americas = is_north_america || cont == "SA" || geo.longitude < -30.0;
    let is_japan = cc == "JP";
    let is_au_nz = matches!(cc.as_str(), "AU" | "NZ");
    let is_apac = is_japan || is_au_nz || geo.longitude > 65.0;
    let is_emea = !is_americas && !is_apac;

    // ------------------------------------------------------------------------
    // 1. FM BROADCAST (Metro hub match + live OSM FM transmitters + regional DAB+/MW/LW)
    // ------------------------------------------------------------------------
    let nearest_hub = METRO_HUBS
        .iter()
        .map(|h| (h, haversine_km(geo.latitude, geo.longitude, h.lat, h.lon)))
        .filter(|(h, dist)| *dist <= h.radius_km)
        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(h, _)| h);

    let mut fm_entries: Vec<(String, u64)> = Vec::new();
    let mut local_dab_bm: Option<FrequencyBookmark> = None;

    if let Some(hub) = nearest_hub {
        for &(name, hz) in hub.fm_stations {
            if hz >= 65_000_000 {
                fm_entries.push((name.to_string(), hz));
            } else {
                out.push(bm(name, LIST_FM_BROADCAST, hz, 10_000.0, DemodMode::Am));
            }
        }
        for &(lbl, target_list, hz, bw, mode) in hub.local_extras {
            let entry = bm(lbl, target_list, hz, bw, mode);
            if local_dab_bm.is_none() && lbl.starts_with("DAB") {
                local_dab_bm = Some(entry.clone());
            }
            out.push(entry);
        }
    }

    // Merge live OpenStreetMap FM transmitters discovered near the visitor
    for st in &geo.osm_fm_stations {
        if (76.0..=108.0).contains(&st.frequency_mhz) {
            let hz = (st.frequency_mhz * 1_000_000.0).round() as u64;
            if !fm_entries
                .iter()
                .any(|(_, existing)| existing.abs_diff(hz) < 50_000)
            {
                fm_entries.push((st.name.clone(), hz));
            }
        }
    }

    if fm_entries.is_empty() {
        if is_japan {
            fm_entries.push((format!("Local FM Low ({city_short})"), 80_000_000));
            fm_entries.push((format!("NHK-FM Band ({city_short})"), 82_500_000));
            fm_entries.push((format!("Wide-FM 1 ({city_short})"), 90_500_000));
            fm_entries.push((format!("Wide-FM 2 ({city_short})"), 93_000_000));
        } else if is_north_america {
            fm_entries.push((format!("NPR / College FM ({city_short})"), 89_500_000));
            fm_entries.push((format!("Local FM Low ({city_short})"), 93_900_000));
            fm_entries.push((format!("Local FM Mid ({city_short})"), 98_100_000));
            fm_entries.push((format!("Local FM High ({city_short})"), 104_300_000));
        } else {
            fm_entries.push((format!("Local FM 1 ({city_short})"), 89_300_000));
            fm_entries.push((format!("Local FM 2 ({city_short})"), 94_300_000));
            fm_entries.push((format!("Local FM 3 ({city_short})"), 99_300_000));
            fm_entries.push((format!("Local FM 4 ({city_short})"), 104_000_000));
        }
    }

    fm_entries.sort_by_key(|(_, hz)| *hz);
    for (name, hz) in &fm_entries {
        out.push(bm(
            name.clone(),
            LIST_FM_BROADCAST,
            *hz,
            200_000.0,
            DemodMode::Wfm,
        ));
    }

    // Regional high-power MW/LW & HF time/broadcast markers
    if matches!(cc.as_str(), "SK" | "CZ" | "HU" | "AT" | "PL" | "RO") {
        out.push(bm("Rádio Patria / Devín MW", LIST_FM_BROADCAST, 1_098_000, 9_000.0, DemodMode::Am));
        out.push(bm("Rádio Patria Košice MW", LIST_FM_BROADCAST, 702_000, 9_000.0, DemodMode::Am));
        out.push(bm("Kossuth Solt 2MW (540k)", LIST_FM_BROADCAST, 540_000, 9_000.0, DemodMode::Am));
        out.push(bm("Polskie Radio 1 LW (225k)", LIST_FM_BROADCAST, 225_000, 9_000.0, DemodMode::Am));
        out.push(bm("Radio Romania LW (153k)", LIST_FM_BROADCAST, 153_000, 9_000.0, DemodMode::Am));
    } else if matches!(cc.as_str(), "GB" | "IE") {
        out.push(bm("BBC Radio 4 LW (198k)", LIST_FM_BROADCAST, 198_000, 9_000.0, DemodMode::Am));
        out.push(bm("BBC Radio 5 Live MW", LIST_FM_BROADCAST, 909_000, 9_000.0, DemodMode::Am));
        out.push(bm("TalkSPORT UK MW", LIST_FM_BROADCAST, 1_089_000, 9_000.0, DemodMode::Am));
    } else if is_north_america {
        out.push(bm("WWV Time Signal 5 MHz", LIST_FM_BROADCAST, 5_000_000, 6_000.0, DemodMode::Am));
        out.push(bm("WWV Time Signal 10 MHz", LIST_FM_BROADCAST, 10_000_000, 6_000.0, DemodMode::Am));
        out.push(bm("WWV Time Signal 15 MHz", LIST_FM_BROADCAST, 15_000_000, 6_000.0, DemodMode::Am));
        out.push(bm("CHU Time Canada 7.85M", LIST_FM_BROADCAST, 7_850_000, 6_000.0, DemodMode::Usb));
    }

    // ------------------------------------------------------------------------
    // 2. AVIATION & MARINE (Live nearby airports + National FIR Radar/VOLMET + Marine/River)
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
            let entry = bm(short_name, LIST_AVIATION_MARINE, hz, 10_000.0, DemodMode::Am);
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

    // National FIR Area Control, Flight Information & VOLMET
    match cc.as_str() {
        "SK" => {
            out.push(bm("Bratislava Radar ACC", LIST_AVIATION_MARINE, 134_475_000, 10_000.0, DemodMode::Am));
            out.push(bm("Bratislava FIC Info", LIST_AVIATION_MARINE, 124_300_000, 10_000.0, DemodMode::Am));
            out.push(bm("Bratislava Info East", LIST_AVIATION_MARINE, 129_350_000, 10_000.0, DemodMode::Am));
            out.push(bm("Bratislava VOLMET", LIST_AVIATION_MARINE, 126_200_000, 10_000.0, DemodMode::Am));
            out.push(bm("Praha VOLMET", LIST_AVIATION_MARINE, 125_525_000, 10_000.0, DemodMode::Am));
            out.push(bm("Wien VOLMET", LIST_AVIATION_MARINE, 126_000_000, 10_000.0, DemodMode::Am));
        }
        "CZ" => {
            out.push(bm("Praha Radar ACC", LIST_AVIATION_MARINE, 133_530_000, 10_000.0, DemodMode::Am));
            out.push(bm("Praha FIC Info", LIST_AVIATION_MARINE, 126_100_000, 10_000.0, DemodMode::Am));
            out.push(bm("Praha VOLMET", LIST_AVIATION_MARINE, 125_525_000, 10_000.0, DemodMode::Am));
        }
        "AT" => {
            out.push(bm("Wien Radar ACC", LIST_AVIATION_MARINE, 128_200_000, 10_000.0, DemodMode::Am));
            out.push(bm("Wien FIC Info", LIST_AVIATION_MARINE, 124_400_000, 10_000.0, DemodMode::Am));
            out.push(bm("Wien VOLMET", LIST_AVIATION_MARINE, 126_000_000, 10_000.0, DemodMode::Am));
        }
        "HU" => {
            out.push(bm("Budapest FIC Info", LIST_AVIATION_MARINE, 125_000_000, 10_000.0, DemodMode::Am));
            out.push(bm("Budapest VOLMET", LIST_AVIATION_MARINE, 127_400_000, 10_000.0, DemodMode::Am));
        }
        "PL" => {
            out.push(bm("Warszawa Radar ACC", LIST_AVIATION_MARINE, 134_925_000, 10_000.0, DemodMode::Am));
            out.push(bm("Warszawa FIS Info", LIST_AVIATION_MARINE, 119_450_000, 10_000.0, DemodMode::Am));
            out.push(bm("Warszawa VOLMET", LIST_AVIATION_MARINE, 127_600_000, 10_000.0, DemodMode::Am));
        }
        "DE" => {
            out.push(bm("Langen FIS Info", LIST_AVIATION_MARINE, 128_950_000, 10_000.0, DemodMode::Am));
            out.push(bm("Frankfurt VOLMET", LIST_AVIATION_MARINE, 135_775_000, 10_000.0, DemodMode::Am));
        }
        "GB" | "IE" => {
            out.push(bm("London Control", LIST_AVIATION_MARINE, 132_600_000, 10_000.0, DemodMode::Am));
            out.push(bm("London VOLMET South", LIST_AVIATION_MARINE, 135_375_000, 10_000.0, DemodMode::Am));
            out.push(bm("Shannon HF VOLMET", LIST_AVIATION_MARINE, 5_505_000, 3_000.0, DemodMode::Usb));
        }
        _ => {}
    }

    out.push(bm("Air Emergency Guard", LIST_AVIATION_MARINE, 121_500_000, 10_000.0, DemodMode::Am));
    out.push(bm("SAR Search & Rescue", LIST_AVIATION_MARINE, 123_100_000, 10_000.0, DemodMode::Am));
    out.push(bm("Air-to-Air Interpilot", LIST_AVIATION_MARINE, 123_450_000, 10_000.0, DemodMode::Am));
    out.push(bm("Mil Air Guard UHF", LIST_AVIATION_MARINE, 243_000_000, 12_500.0, DemodMode::Am));

    if is_north_america {
        out.push(bm("FAA Flight Service", LIST_AVIATION_MARINE, 122_200_000, 10_000.0, DemodMode::Am));
        out.push(bm("Air-to-Air VFR (NA)", LIST_AVIATION_MARINE, 122_750_000, 10_000.0, DemodMode::Am));
        out.push(bm("Multicom Uncontrolled", LIST_AVIATION_MARINE, 122_900_000, 10_000.0, DemodMode::Am));
        out.push(bm("Helicopter Air-to-Air", LIST_AVIATION_MARINE, 123_025_000, 10_000.0, DemodMode::Am));
        out.push(bm("Glider Air-to-Air (NA)", LIST_AVIATION_MARINE, 123_300_000, 10_000.0, DemodMode::Am));
        out.push(bm("ACARS Primary (NA)", LIST_AVIATION_MARINE, 131_550_000, 12_500.0, DemodMode::Am));
        out.push(bm("ACARS Secondary (NA)", LIST_AVIATION_MARINE, 130_025_000, 12_500.0, DemodMode::Am));
        out.push(bm("VDL2 Aviation Data", LIST_AVIATION_MARINE, 136_975_000, 25_000.0, DemodMode::Raw));
        out.push(bm("UAT ADS-B 978 MHz", LIST_AVIATION_MARINE, 978_000_000, 240_000.0, DemodMode::Raw));
        // All 7 NOAA / Environment Canada Weather Radio channels
        out.push(bm("NOAA Weather WX1", LIST_AVIATION_MARINE, 162_550_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("NOAA Weather WX2", LIST_AVIATION_MARINE, 162_400_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("NOAA Weather WX3", LIST_AVIATION_MARINE, 162_475_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("NOAA Weather WX4", LIST_AVIATION_MARINE, 162_425_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("NOAA Weather WX5", LIST_AVIATION_MARINE, 162_450_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("NOAA Weather WX6", LIST_AVIATION_MARINE, 162_500_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("NOAA Weather WX7", LIST_AVIATION_MARINE, 162_525_000, 12_500.0, DemodMode::Nfm));
    } else {
        out.push(bm("Glider / Sailplane EU", LIST_AVIATION_MARINE, 123_375_000, 10_000.0, DemodMode::Am));
        out.push(bm("ACARS Primary EU", LIST_AVIATION_MARINE, 131_725_000, 12_500.0, DemodMode::Am));
        out.push(bm("ACARS Secondary EU", LIST_AVIATION_MARINE, 131_525_000, 12_500.0, DemodMode::Am));
        out.push(bm("ACARS Global Intl", LIST_AVIATION_MARINE, 131_825_000, 12_500.0, DemodMode::Am));
        out.push(bm("VDL2 Main (136.975M)", LIST_AVIATION_MARINE, 136_975_000, 25_000.0, DemodMode::Raw));
        out.push(bm("VDL2 Alt (136.725M)", LIST_AVIATION_MARINE, 136_725_000, 25_000.0, DemodMode::Raw));
    }

    out.push(bm("ADS-B / Mode-S 1090M", LIST_AVIATION_MARINE, 1_090_000_000, 240_000.0, DemodMode::Raw));
    out.push(bm("Marine Ch 16 Distress", LIST_AVIATION_MARINE, 156_800_000, 12_500.0, DemodMode::Nfm));
    out.push(bm("Marine Ch 09 Calling", LIST_AVIATION_MARINE, 156_450_000, 12_500.0, DemodMode::Nfm));
    if matches!(cc.as_str(), "SK" | "AT" | "HU" | "DE" | "RO" | "HR" | "RS" | "NL") {
        out.push(bm("Danube / Inland Ch 10", LIST_AVIATION_MARINE, 156_500_000, 12_500.0, DemodMode::Nfm));
    }
    out.push(bm("Marine Ch 13 Nav", LIST_AVIATION_MARINE, 156_650_000, 12_500.0, DemodMode::Nfm));
    out.push(bm("Marine Ch 70 DSC", LIST_AVIATION_MARINE, 156_525_000, 12_500.0, DemodMode::Nfm));
    out.push(bm("AIS 1 Marine Data", LIST_AVIATION_MARINE, 161_975_000, 12_500.0, DemodMode::Nfm));
    out.push(bm("AIS 2 Marine Data", LIST_AVIATION_MARINE, 162_025_000, 12_500.0, DemodMode::Nfm));

    // ------------------------------------------------------------------------
    // 3. AMATEUR RADIO (Dedicated group: local repeaters + regional VHF/UHF + HF nets)
    // ------------------------------------------------------------------------
    let mut top_repeaters: Vec<FrequencyBookmark> = Vec::new();
    for rep in geo.nearby_repeaters.iter().take(14) {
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
            let entry = bm(
                label,
                LIST_AMATEUR_RADIO,
                rep.frequency_hz,
                12_500.0,
                DemodMode::Nfm,
            );
            if top_repeaters.len() < 2 {
                top_repeaters.push(entry.clone());
            }
            out.push(entry);
        }
    }

    // Regional VHF / UHF Calling, Simplex, SOTA, APRS, Digital Voice & Weak-Signal
    if is_north_america {
        out.push(bm("6m FM Calling (NA)", LIST_AMATEUR_RADIO, 52_525_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("6m SSB Calling", LIST_AMATEUR_RADIO, 50_125_000, 2_800.0, DemodMode::Usb));
        out.push(bm("6m FT8", LIST_AMATEUR_RADIO, 50_313_000, 3_000.0, DemodMode::Usb));
        out.push(bm("2m National Simplex", LIST_AMATEUR_RADIO, 146_520_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("2m Simplex Alt 1", LIST_AMATEUR_RADIO, 146_550_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("2m Simplex Alt 2", LIST_AMATEUR_RADIO, 146_580_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("2m SSB Calling (NA)", LIST_AMATEUR_RADIO, 144_200_000, 2_800.0, DemodMode::Usb));
        out.push(bm("2m FT8", LIST_AMATEUR_RADIO, 144_174_000, 3_000.0, DemodMode::Usb));
        out.push(bm("APRS North America", LIST_AMATEUR_RADIO, 144_390_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("1.25m Calling (NA)", LIST_AMATEUR_RADIO, 223_500_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("70cm National Simplex", LIST_AMATEUR_RADIO, 446_000_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("70cm DMR Simplex (NA)", LIST_AMATEUR_RADIO, 441_000_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("70cm SSB Calling (NA)", LIST_AMATEUR_RADIO, 432_100_000, 2_800.0, DemodMode::Usb));
        out.push(bm("23cm FM Simplex (NA)", LIST_AMATEUR_RADIO, 1_294_500_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("23cm SSB Calling (NA)", LIST_AMATEUR_RADIO, 1_296_100_000, 2_800.0, DemodMode::Usb));
        out.push(bm("80m NA Ragchew LSB", LIST_AMATEUR_RADIO, 3_850_000, 2_800.0, DemodMode::Lsb));
        out.push(bm("75m Regional Net LSB", LIST_AMATEUR_RADIO, 3_916_000, 2_800.0, DemodMode::Lsb));
    } else if is_japan {
        out.push(bm("6m FM Calling (JP)", LIST_AMATEUR_RADIO, 51_000_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("6m FT8", LIST_AMATEUR_RADIO, 50_313_000, 3_000.0, DemodMode::Usb));
        out.push(bm("2m FM Calling (JP)", LIST_AMATEUR_RADIO, 145_000_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("2m SSB Calling", LIST_AMATEUR_RADIO, 144_200_000, 2_800.0, DemodMode::Usb));
        out.push(bm("APRS Japan", LIST_AMATEUR_RADIO, 144_660_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("70cm FM Calling (JP)", LIST_AMATEUR_RADIO, 433_000_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("70cm D-STAR Calling", LIST_AMATEUR_RADIO, 433_300_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("40m JA Domestic LSB", LIST_AMATEUR_RADIO, 7_060_000, 2_800.0, DemodMode::Lsb));
    } else if is_au_nz {
        out.push(bm("6m Calling (VK/ZL)", LIST_AMATEUR_RADIO, 52_525_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("6m FT8", LIST_AMATEUR_RADIO, 50_313_000, 3_000.0, DemodMode::Usb));
        out.push(bm("2m FM Calling (VK/ZL)", LIST_AMATEUR_RADIO, 146_500_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("2m SSB Calling", LIST_AMATEUR_RADIO, 144_200_000, 2_800.0, DemodMode::Usb));
        out.push(bm("APRS AU/NZ", LIST_AMATEUR_RADIO, 145_175_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("70cm Calling (VK/ZL)", LIST_AMATEUR_RADIO, 439_000_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("40m VK Travellers LSB", LIST_AMATEUR_RADIO, 7_113_000, 2_800.0, DemodMode::Lsb));
    } else {
        // Europe / ITU Region 1
        out.push(bm("6m SSB DX Calling", LIST_AMATEUR_RADIO, 50_150_000, 2_800.0, DemodMode::Usb));
        out.push(bm("6m FT8", LIST_AMATEUR_RADIO, 50_313_000, 3_000.0, DemodMode::Usb));
        out.push(bm("6m FM Calling (R1)", LIST_AMATEUR_RADIO, 51_510_000, 12_500.0, DemodMode::Nfm));
        if matches!(cc.as_str(), "SK" | "CZ" | "GB" | "IE" | "PL" | "HU" | "SI" | "HR" | "NL" | "DK" | "FI" | "NO") {
            out.push(bm("4m FM Calling (70M)", LIST_AMATEUR_RADIO, 70_450_000, 12_500.0, DemodMode::Nfm));
            out.push(bm("4m SSB/CW Calling", LIST_AMATEUR_RADIO, 70_200_000, 2_800.0, DemodMode::Usb));
        }
        out.push(bm("2m FM Calling (R1)", LIST_AMATEUR_RADIO, 145_500_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("2m Simplex / SOTA 1", LIST_AMATEUR_RADIO, 145_525_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("2m Simplex / SOTA 2", LIST_AMATEUR_RADIO, 145_550_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("2m SSB/CW DX Calling", LIST_AMATEUR_RADIO, 144_300_000, 2_800.0, DemodMode::Usb));
        out.push(bm("2m FT8 (R1)", LIST_AMATEUR_RADIO, 144_174_000, 3_000.0, DemodMode::Usb));
        out.push(bm("APRS Europe (144.800)", LIST_AMATEUR_RADIO, 144_800_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("2m C4FM / Digital Call", LIST_AMATEUR_RADIO, 144_625_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("70cm FM Calling (R1)", LIST_AMATEUR_RADIO, 433_500_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("70cm Simplex / SOTA", LIST_AMATEUR_RADIO, 433_525_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("70cm DMR Simplex (R1)", LIST_AMATEUR_RADIO, 433_450_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("70cm C4FM Simplex (R1)", LIST_AMATEUR_RADIO, 433_400_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("70cm SSB/CW Calling", LIST_AMATEUR_RADIO, 432_200_000, 2_800.0, DemodMode::Usb));
        out.push(bm("70cm FT8", LIST_AMATEUR_RADIO, 432_174_000, 3_000.0, DemodMode::Usb));
        out.push(bm("23cm FM Calling (R1)", LIST_AMATEUR_RADIO, 1_297_500_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("23cm SSB/CW DX", LIST_AMATEUR_RADIO, 1_296_200_000, 2_800.0, DemodMode::Usb));

        // Country-specific 80m & 40m Ragchew Nets
        match cc.as_str() {
            "SK" | "CZ" => {
                out.push(bm("80m OM/OK Net LSB", LIST_AMATEUR_RADIO, 3_756_000, 2_800.0, DemodMode::Lsb));
                out.push(bm("80m OM Morning LSB", LIST_AMATEUR_RADIO, 3_768_000, 2_800.0, DemodMode::Lsb));
                out.push(bm("80m OK/OM Evening LSB", LIST_AMATEUR_RADIO, 3_773_000, 2_800.0, DemodMode::Lsb));
            }
            "DE" | "AT" | "CH" => {
                out.push(bm("80m DL/OE/HB9 Runde", LIST_AMATEUR_RADIO, 3_650_000, 2_800.0, DemodMode::Lsb));
                out.push(bm("40m DARC Info LSB", LIST_AMATEUR_RADIO, 7_185_000, 2_800.0, DemodMode::Lsb));
            }
            "GB" | "IE" => {
                out.push(bm("80m UK/EI SSB LSB", LIST_AMATEUR_RADIO, 3_760_000, 2_800.0, DemodMode::Lsb));
                out.push(bm("40m UK Roamers LSB", LIST_AMATEUR_RADIO, 7_160_000, 2_800.0, DemodMode::Lsb));
            }
            "PL" => {
                out.push(bm("80m SP Ragchew LSB", LIST_AMATEUR_RADIO, 3_715_000, 2_800.0, DemodMode::Lsb));
            }
            "HU" => {
                out.push(bm("80m HA Ragchew LSB", LIST_AMATEUR_RADIO, 3_740_000, 2_800.0, DemodMode::Lsb));
            }
            _ => {
                out.push(bm("80m DX Window LSB", LIST_AMATEUR_RADIO, 3_795_000, 2_800.0, DemodMode::Lsb));
            }
        }
    }

    // Global HF Amateur Digital, SSTV, CW & DX Centers
    out.push(bm("160m FT8", LIST_AMATEUR_RADIO, 1_840_000, 3_000.0, DemodMode::Usb));
    out.push(bm("80m FT8", LIST_AMATEUR_RADIO, 3_573_000, 3_000.0, DemodMode::Usb));
    out.push(bm("40m CW QRP Center", LIST_AMATEUR_RADIO, 7_030_000, 600.0, DemodMode::Cw));
    out.push(bm("40m WSPR Beacon", LIST_AMATEUR_RADIO, 7_038_600, 2_500.0, DemodMode::Usb));
    out.push(bm("40m FT8", LIST_AMATEUR_RADIO, 7_074_000, 3_000.0, DemodMode::Usb));
    out.push(bm("40m JS8Call", LIST_AMATEUR_RADIO, 7_078_000, 2_800.0, DemodMode::Usb));
    out.push(bm("20m CW QRP Center", LIST_AMATEUR_RADIO, 14_060_000, 600.0, DemodMode::Cw));
    out.push(bm("20m FT8", LIST_AMATEUR_RADIO, 14_074_000, 3_000.0, DemodMode::Usb));
    out.push(bm("20m JS8Call", LIST_AMATEUR_RADIO, 14_078_000, 2_800.0, DemodMode::Usb));
    out.push(bm("20m WSPR Beacon", LIST_AMATEUR_RADIO, 14_095_600, 2_500.0, DemodMode::Usb));
    out.push(bm("20m SSTV Calling", LIST_AMATEUR_RADIO, 14_230_000, 3_000.0, DemodMode::Usb));
    out.push(bm("20m IARU Emergency", LIST_AMATEUR_RADIO, 14_300_000, 2_800.0, DemodMode::Usb));
    out.push(bm("15m FT8", LIST_AMATEUR_RADIO, 21_074_000, 3_000.0, DemodMode::Usb));
    out.push(bm("10m FT8", LIST_AMATEUR_RADIO, 28_074_000, 3_000.0, DemodMode::Usb));
    out.push(bm("10m SSB DX Calling", LIST_AMATEUR_RADIO, 28_400_000, 2_800.0, DemodMode::Usb));
    out.push(bm("10m FM Simplex", LIST_AMATEUR_RADIO, 29_600_000, 12_500.0, DemodMode::Nfm));

    // ------------------------------------------------------------------------
    // 4. SATELLITES (Dedicated group: Space Stations, Weather, Geostationary, LEO & Radiosondes)
    // ------------------------------------------------------------------------
    // Crewed Space Stations
    out.push(bm("ISS Voice Downlink", LIST_SATELLITES, 145_800_000, 12_500.0, DemodMode::Nfm));
    out.push(bm("ISS APRS Digipeater", LIST_SATELLITES, 145_825_000, 12_500.0, DemodMode::Nfm));
    out.push(bm("ISS Crossband FM Rpt", LIST_SATELLITES, 437_800_000, 12_500.0, DemodMode::Nfm));
    out.push(bm("CSS Tiangong FM Rpt", LIST_SATELLITES, 436_510_000, 12_500.0, DemodMode::Nfm));

    // Polar Weather Satellites (137 MHz VHF & L-Band HRPT)
    out.push(bm("Meteor-M N2-3 LRPT", LIST_SATELLITES, 137_900_000, 120_000.0, DemodMode::Raw));
    out.push(bm("Meteor-M N2-4 LRPT", LIST_SATELLITES, 137_100_000, 120_000.0, DemodMode::Raw));
    out.push(bm("NOAA 15 APT Weather", LIST_SATELLITES, 137_620_000, 40_000.0, DemodMode::Raw));
    out.push(bm("NOAA 18 APT Weather", LIST_SATELLITES, 137_912_500, 40_000.0, DemodMode::Raw));
    out.push(bm("NOAA 19 APT Weather", LIST_SATELLITES, 137_100_000, 40_000.0, DemodMode::Raw));
    out.push(bm("ORBCOMM VHF Sat Data", LIST_SATELLITES, 137_460_000, 15_000.0, DemodMode::Nfm));
    out.push(bm("Meteor/NOAA HRPT L", LIST_SATELLITES, 1_704_500_000, 240_000.0, DemodMode::Raw));

    // Hemisphere / Longitude-Specific Geostationary Satellites
    if is_emea {
        // Es'hail-2 / QO-100 footprint covers Europe, Africa, Middle East & W. Asia (9750 MHz LNB LO -> 739 MHz IF)
        out.push(bm("QO-100 NB Beacon LNB", LIST_SATELLITES, 739_500_000, 2_800.0, DemodMode::Usb));
        out.push(bm("QO-100 SSB Center LNB", LIST_SATELLITES, 739_750_000, 2_800.0, DemodMode::Usb));
        out.push(bm("QO-100 EmComm LNB", LIST_SATELLITES, 739_850_000, 2_800.0, DemodMode::Usb));
        out.push(bm("Elektro-L Weather LRIT", LIST_SATELLITES, 1_691_000_000, 240_000.0, DemodMode::Raw));
        out.push(bm("Inmarsat-4F2 EMEA Aero", LIST_SATELLITES, 1_545_125_000, 4_000.0, DemodMode::Usb));
        out.push(bm("Inmarsat STD-C EMEA", LIST_SATELLITES, 1_537_700_000, 4_000.0, DemodMode::Usb));
        out.push(bm("Thuraya L-Band EMEA", LIST_SATELLITES, 1_552_000_000, 50_000.0, DemodMode::Raw));
    } else if is_americas {
        out.push(bm("GOES-16/18 HRIT Weather", LIST_SATELLITES, 1_694_100_000, 240_000.0, DemodMode::Raw));
        out.push(bm("GOES DRGS Telemetry", LIST_SATELLITES, 1_679_900_000, 100_000.0, DemodMode::Raw));
        out.push(bm("Inmarsat-4F3 Americas", LIST_SATELLITES, 1_545_800_000, 4_000.0, DemodMode::Usb));
        out.push(bm("Inmarsat STD-C Americas", LIST_SATELLITES, 1_539_500_000, 4_000.0, DemodMode::Usb));
    } else {
        out.push(bm("GK-2A Geo-Kompsat LRIT", LIST_SATELLITES, 1_692_140_000, 240_000.0, DemodMode::Raw));
        out.push(bm("Inmarsat-4F1 APAC", LIST_SATELLITES, 1_545_600_000, 4_000.0, DemodMode::Usb));
        out.push(bm("Thuraya L-Band APAC", LIST_SATELLITES, 1_552_000_000, 50_000.0, DemodMode::Raw));
    }

    // Amateur LEO FM & Linear Transponder Satellites
    out.push(bm("SO-50 SaudiSat-1C FM", LIST_SATELLITES, 436_795_000, 15_000.0, DemodMode::Nfm));
    out.push(bm("AO-91 RadFxSat FM", LIST_SATELLITES, 145_960_000, 15_000.0, DemodMode::Nfm));
    out.push(bm("PO-101 Diwata-2 FM", LIST_SATELLITES, 145_900_000, 15_000.0, DemodMode::Nfm));
    out.push(bm("TEVEL FM CubeSats", LIST_SATELLITES, 436_400_000, 15_000.0, DemodMode::Nfm));
    out.push(bm("LilacSat-2 CAS-3H FM", LIST_SATELLITES, 437_200_000, 15_000.0, DemodMode::Nfm));
    out.push(bm("SONATE-2 APRS / SSTV", LIST_SATELLITES, 145_880_000, 15_000.0, DemodMode::Nfm));
    out.push(bm("RS-44 Linear Center", LIST_SATELLITES, 435_640_000, 3_000.0, DemodMode::Usb));
    out.push(bm("JO-97 Linear Center", LIST_SATELLITES, 145_865_000, 3_000.0, DemodMode::Usb));
    out.push(bm("AO-73 FUNcube-1 Tlm", LIST_SATELLITES, 145_935_000, 3_000.0, DemodMode::Usb));
    out.push(bm("AO-7 Mode B Linear", LIST_SATELLITES, 145_950_000, 3_000.0, DemodMode::Usb));

    // Regional Weather Balloon Radiosondes (400–406 MHz)
    let primary_sonde_bm = match cc.as_str() {
        "SK" => {
            let s1 = bm("SHMÚ Gánovce RS41", LIST_SATELLITES, 403_000_000, 12_500.0, DemodMode::Nfm);
            out.push(s1.clone());
            out.push(bm("Wien Hohe Warte RS41", LIST_SATELLITES, 403_500_000, 12_500.0, DemodMode::Nfm));
            out.push(bm("Budapest RS41 Sonde", LIST_SATELLITES, 403_220_000, 12_500.0, DemodMode::Nfm));
            out.push(bm("Prostějov ČHMÚ RS41", LIST_SATELLITES, 403_100_000, 12_500.0, DemodMode::Nfm));
            s1
        }
        "CZ" => {
            let s1 = bm("Praha-Libuš ČHMÚ RS41", LIST_SATELLITES, 403_900_000, 12_500.0, DemodMode::Nfm);
            out.push(s1.clone());
            out.push(bm("Prostějov ČHMÚ RS41", LIST_SATELLITES, 403_100_000, 12_500.0, DemodMode::Nfm));
            s1
        }
        "AT" | "DE" | "CH" => {
            let s1 = bm("DWD / GeoSphere RS41", LIST_SATELLITES, 403_500_000, 12_500.0, DemodMode::Nfm);
            out.push(s1.clone());
            out.push(bm("MeteoSwiss Payerne", LIST_SATELLITES, 403_300_000, 12_500.0, DemodMode::Nfm));
            s1
        }
        _ => {
            let s1 = bm("Vaisala RS41 Sonde", LIST_SATELLITES, 403_000_000, 12_500.0, DemodMode::Nfm);
            out.push(s1.clone());
            s1
        }
    };

    // Global L-Band Satcom & GNSS
    out.push(bm("Iridium Ring Alert", LIST_SATELLITES, 1_626_270_000, 40_000.0, DemodMode::Raw));
    out.push(bm("Iridium Simplex Data", LIST_SATELLITES, 1_626_104_000, 40_000.0, DemodMode::Raw));
    out.push(bm("GPS L1 / Galileo E1", LIST_SATELLITES, 1_575_420_000, 240_000.0, DemodMode::Raw));
    out.push(bm("GLONASS L1 Center", LIST_SATELLITES, 1_602_000_000, 240_000.0, DemodMode::Raw));

    // ------------------------------------------------------------------------
    // 5. ISM & PMR (Regional license-free voice, shared VHF/UHF, CB, LoRa, Meshtastic)
    // ------------------------------------------------------------------------
    let primary_pmr_bm: FrequencyBookmark;
    let primary_mesh_bm: FrequencyBookmark;

    if is_north_america {
        primary_pmr_bm = bm("FRS / GMRS Ch 1", LIST_ISM_PMR, 462_562_500, 12_500.0, DemodMode::Nfm);
        primary_mesh_bm = bm("Meshtastic US915", LIST_ISM_PMR, 906_875_000, 240_000.0, DemodMode::Raw);
        out.push(bm("CB Ch 9 Emergency", LIST_ISM_PMR, 27_065_000, 8_000.0, DemodMode::Am));
        out.push(bm("CB Ch 19 Highway", LIST_ISM_PMR, 27_185_000, 8_000.0, DemodMode::Am));
        out.push(bm("MURS Ch 1 (151.820)", LIST_ISM_PMR, 151_820_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("MURS Ch 3 (151.940)", LIST_ISM_PMR, 151_940_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("MURS Ch 4 Blue Dot", LIST_ISM_PMR, 154_570_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("MURS Ch 5 Green Dot", LIST_ISM_PMR, 154_600_000, 12_500.0, DemodMode::Nfm));
        out.push(primary_pmr_bm.clone());
        out.push(bm("FRS Ch 3 Wilderness", LIST_ISM_PMR, 462_612_500, 12_500.0, DemodMode::Nfm));
        out.push(bm("FRS / GMRS Ch 16 4x4", LIST_ISM_PMR, 462_575_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("FRS / GMRS Ch 20", LIST_ISM_PMR, 462_675_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("ISM 315 MHz Keyfobs", LIST_ISM_PMR, 315_000_000, 25_000.0, DemodMode::Am));
        out.push(bm("ISM 433.92 Weather", LIST_ISM_PMR, 433_920_000, 25_000.0, DemodMode::Am));
        out.push(primary_mesh_bm.clone());
        out.push(bm("LoRaWAN US915 Uplink", LIST_ISM_PMR, 903_900_000, 125_000.0, DemodMode::Raw));
        out.push(bm("ISM 915 MHz Center", LIST_ISM_PMR, 915_000_000, 125_000.0, DemodMode::Raw));
    } else if is_au_nz {
        primary_pmr_bm = bm("UHF CB Ch 40 Highway", LIST_ISM_PMR, 477_400_000, 12_500.0, DemodMode::Nfm);
        primary_mesh_bm = bm("Meshtastic AU915", LIST_ISM_PMR, 916_875_000, 240_000.0, DemodMode::Raw);
        out.push(bm("CB 27 MHz Ch 8", LIST_ISM_PMR, 27_055_000, 8_000.0, DemodMode::Am));
        out.push(bm("UHF CB Ch 5 Emerg", LIST_ISM_PMR, 476_525_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("UHF CB Ch 11 Call", LIST_ISM_PMR, 476_675_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("UHF CB Ch 18 Caravan", LIST_ISM_PMR, 476_850_000, 12_500.0, DemodMode::Nfm));
        out.push(primary_pmr_bm.clone());
        out.push(bm("LIPD 433.92 Sensors", LIST_ISM_PMR, 433_920_000, 25_000.0, DemodMode::Am));
        out.push(primary_mesh_bm.clone());
    } else if is_japan {
        primary_pmr_bm = bm("Specific Low Power JP", LIST_ISM_PMR, 422_200_000, 12_500.0, DemodMode::Nfm);
        primary_mesh_bm = bm("Meshtastic JP920", LIST_ISM_PMR, 920_600_000, 125_000.0, DemodMode::Raw);
        out.push(bm("Digital Conv 351M", LIST_ISM_PMR, 351_200_000, 12_500.0, DemodMode::Nfm));
        out.push(primary_pmr_bm.clone());
        out.push(bm("Telemeter 429 MHz JP", LIST_ISM_PMR, 429_250_000, 12_500.0, DemodMode::Nfm));
        out.push(primary_mesh_bm.clone());
    } else {
        // Europe / ITU Region 1
        primary_pmr_bm = bm("PMR446 Ch 1 Calling", LIST_ISM_PMR, 446_006_250, 12_500.0, DemodMode::Nfm);
        primary_mesh_bm = bm("Meshtastic EU868", LIST_ISM_PMR, 869_525_000, 240_000.0, DemodMode::Raw);

        let cb_offset: i64 = if cc == "PL" { -5_000 } else { 0 };
        out.push(bm(
            "CB Ch 9 Emergency",
            LIST_ISM_PMR,
            (27_065_000i64 + cb_offset) as u64,
            8_000.0,
            DemodMode::Nfm,
        ));
        out.push(bm(
            "CB Ch 19 Truckers",
            LIST_ISM_PMR,
            (27_185_000i64 + cb_offset) as u64,
            8_000.0,
            DemodMode::Am,
        ));

        // Slovak & Czech license-free shared VHF/UHF frequencies ("Zdieľané frekvencie" VPR/VO-R)
        if matches!(cc.as_str(), "SK" | "CZ") {
            out.push(bm("Zdieľaná VHF 172.650", LIST_ISM_PMR, 172_650_000, 12_500.0, DemodMode::Nfm));
            out.push(bm("Zdieľaná VHF 172.725", LIST_ISM_PMR, 172_725_000, 12_500.0, DemodMode::Nfm));
            out.push(bm("Zdieľaná VHF 172.975", LIST_ISM_PMR, 172_975_000, 12_500.0, DemodMode::Nfm));
            out.push(bm("Zdieľaná UHF 448.490", LIST_ISM_PMR, 448_490_000, 12_500.0, DemodMode::Nfm));
            out.push(bm("Zdieľaná UHF 448.570", LIST_ISM_PMR, 448_570_000, 12_500.0, DemodMode::Nfm));
            out.push(bm("Zdieľaná UHF 449.770", LIST_ISM_PMR, 449_770_000, 12_500.0, DemodMode::Nfm));
        } else if cc == "DE" {
            out.push(bm("Freenet Ch 1 (DE)", LIST_ISM_PMR, 149_025_000, 12_500.0, DemodMode::Nfm));
            out.push(bm("Freenet Ch 3 (DE)", LIST_ISM_PMR, 149_050_000, 12_500.0, DemodMode::Nfm));
            out.push(bm("Freenet Ch 6 (DE)", LIST_ISM_PMR, 149_112_500, 12_500.0, DemodMode::Nfm));
        } else if matches!(cc.as_str(), "SE" | "NO") {
            out.push(bm("KDR 444 Ch 1 (Nordic)", LIST_ISM_PMR, 444_600_000, 12_500.0, DemodMode::Nfm));
            out.push(bm("Jaktradio 155 MHz", LIST_ISM_PMR, 155_425_000, 12_500.0, DemodMode::Nfm));
        }

        out.push(primary_pmr_bm.clone());
        out.push(bm("PMR446 Ch 2 Outdoor", LIST_ISM_PMR, 446_018_750, 12_500.0, DemodMode::Nfm));
        out.push(bm("PMR446 Ch 3 EmComm", LIST_ISM_PMR, 446_031_250, 12_500.0, DemodMode::Nfm));
        out.push(bm("PMR446 Ch 7 Hills/SOTA", LIST_ISM_PMR, 446_081_250, 12_500.0, DemodMode::Nfm));
        out.push(bm("PMR446 Ch 8 Mountain", LIST_ISM_PMR, 446_093_750, 12_500.0, DemodMode::Nfm));
        out.push(bm("dPMR446 Digital Ch 1", LIST_ISM_PMR, 446_103_125, 12_500.0, DemodMode::Nfm));
        out.push(bm("LoRa EU433", LIST_ISM_PMR, 433_175_000, 125_000.0, DemodMode::Raw));
        out.push(bm("ISM 433.92 Weather/Key", LIST_ISM_PMR, 433_920_000, 25_000.0, DemodMode::Am));
        out.push(bm("LPD433 Ch 1 (433.075)", LIST_ISM_PMR, 433_075_000, 12_500.0, DemodMode::Nfm));
        out.push(bm("LoRaWAN EU868 Ch 1", LIST_ISM_PMR, 868_100_000, 125_000.0, DemodMode::Raw));
        out.push(bm("SRD 868.3 Weather/Home", LIST_ISM_PMR, 868_300_000, 25_000.0, DemodMode::Nfm));
        out.push(bm("Wireless M-Bus Meters", LIST_ISM_PMR, 868_950_000, 30_000.0, DemodMode::Nfm));
        out.push(primary_mesh_bm.clone());
        out.push(bm("MeshCore EU868", LIST_ISM_PMR, 869_618_000, 240_000.0, DemodMode::Raw));
    }

    // ------------------------------------------------------------------------
    // 6. GENERAL (Best local dashboard across FM, DAB+, Air, Ham, Sat & ISM)
    // ------------------------------------------------------------------------
    for (name, hz) in fm_entries.iter().take(6) {
        out.push(bm(name.clone(), LIST_GENERAL, *hz, 200_000.0, DemodMode::Wfm));
    }
    if let Some(dab) = local_dab_bm {
        out.push(bm(dab.name, LIST_GENERAL, dab.frequency_hz, dab.bandwidth_hz, dab.mode));
    }
    if top_airports.is_empty() {
        out.push(bm("Air Emergency", LIST_GENERAL, 121_500_000, 10_000.0, DemodMode::Am));
    } else {
        for ap_bm in top_airports {
            out.push(bm(
                ap_bm.name,
                LIST_GENERAL,
                ap_bm.frequency_hz,
                ap_bm.bandwidth_hz,
                ap_bm.mode,
            ));
        }
    }
    for rep_bm in top_repeaters {
        out.push(bm(
            rep_bm.name,
            LIST_GENERAL,
            rep_bm.frequency_hz,
            rep_bm.bandwidth_hz,
            rep_bm.mode,
        ));
    }
    out.push(bm("ISS Voice Downlink", LIST_GENERAL, 145_800_000, 12_500.0, DemodMode::Nfm));
    out.push(bm("Meteor-M2 LRPT Sat", LIST_GENERAL, 137_900_000, 120_000.0, DemodMode::Raw));
    out.push(bm(
        primary_sonde_bm.name,
        LIST_GENERAL,
        primary_sonde_bm.frequency_hz,
        primary_sonde_bm.bandwidth_hz,
        primary_sonde_bm.mode,
    ));
    out.push(bm(
        primary_pmr_bm.name,
        LIST_GENERAL,
        primary_pmr_bm.frequency_hz,
        primary_pmr_bm.bandwidth_hz,
        primary_pmr_bm.mode,
    ));
    out.push(bm("ISM 433.92 Sensors", LIST_GENERAL, 433_920_000, 25_000.0, DemodMode::Am));
    out.push(bm(
        primary_mesh_bm.name,
        LIST_GENERAL,
        primary_mesh_bm.frequency_hz,
        primary_mesh_bm.bandwidth_hz,
        primary_mesh_bm.mode,
    ));
    out.push(bm("ADS-B 1090 MHz", LIST_GENERAL, 1_090_000_000, 240_000.0, DemodMode::Raw));

    // Deduplicate within each list by (list_name, frequency_hz, name_prefix)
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
    fn banska_bystrica_populates_separate_amateur_and_satellite_lists_with_rich_presets() {
        let geo = GeoLocationInfo {
            city: "Banská Bystrica".into(),
            region: "Banskobystrický".into(),
            country_code: "SK".into(),
            continent_code: "EU".into(),
            latitude: 48.7386,
            longitude: 19.1477,
            nearby_airports: vec![LiveAirportFreq {
                icao: "LZSL".into(),
                airport_name: "Letisko Sliač".into(),
                freq_type: "TWR".into(),
                description: "SLIAČ TOWER".into(),
                frequency_mhz: 122.9,
                distance_km: 11.2,
            }],
            nearby_repeaters: vec![LiveRepeaterFreq {
                callsign: "OM0OAF".into(),
                city: "Banska Bystrica, Slovakia".into(),
                mode: "DMR".into(),
                frequency_hz: 439_125_000,
                distance_km: 2.8,
            }],
            osm_fm_stations: Vec::new(),
        };

        let list = build_localized_bookmarks(&geo);
        // Zero items remain in legacy "Amateur & Sat"
        assert!(!list.iter().any(|b| b.list_name == "Amateur & Sat"));

        // FM Broadcast has local Suchá hora / Laskomer / DAB+ / Patria MW
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_FM_BROADCAST && b.frequency_hz == 90_100_000));
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_FM_BROADCAST && b.name.contains("DAB+ Stred")));

        // Aviation & Marine has Sliač + Bratislava Radar/VOLMET + Danube Ch 10
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_AVIATION_MARINE && b.name.contains("LZSL")));
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_AVIATION_MARINE && b.name.contains("Bratislava VOLMET")));
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_AVIATION_MARINE && b.name.contains("Danube")));

        // Amateur Radio has OM0OAF + 4m Calling + 80m OM/OK Net, and does NOT have ISS/Meteor
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_AMATEUR_RADIO && b.name.contains("OM0OAF")));
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_AMATEUR_RADIO && b.name.contains("80m OM/OK")));
        assert!(!list
            .iter()
            .any(|b| b.list_name == LIST_AMATEUR_RADIO && b.name.contains("Meteor")));

        // Satellites has ISS, Meteor-M, QO-100 (EMEA footprint), and SHMÚ Gánovce RS41 Radiosonde
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_SATELLITES && b.name.contains("ISS Voice")));
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_SATELLITES && b.name.contains("QO-100")));
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_SATELLITES && b.name.contains("SHMÚ Gánovce")));

        // ISM & PMR has Slovak Zdieľané VHF/UHF + PMR446 + Meshtastic EU868
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_ISM_PMR && b.name.contains("Zdieľaná VHF")));
    }

    #[test]
    fn north_america_gets_goes_sat_frs_noaa_and_us_simplex() {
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
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_FM_BROADCAST && b.frequency_hz == 100_300_000));
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_ISM_PMR && b.name.contains("FRS")));
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_AVIATION_MARINE && b.name.contains("NOAA Weather WX1")));
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_AMATEUR_RADIO && b.frequency_hz == 146_520_000));
        // Americas longitude gets GOES-16/18 instead of EMEA QO-100
        assert!(list
            .iter()
            .any(|b| b.list_name == LIST_SATELLITES && b.name.contains("GOES-16/18")));
        assert!(!list
            .iter()
            .any(|b| b.list_name == LIST_SATELLITES && b.name.contains("QO-100")));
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
            bookmarks: vec![
                FrequencyBookmark {
                    name: "My Local Repeater".into(),
                    list_name: "Amateur & Sat".into(),
                    frequency_hz: 145_625_000,
                    bandwidth_hz: 12_500.0,
                    mode: DemodMode::Nfm,
                    user_custom: true,
                },
                FrequencyBookmark {
                    name: "My CubeSat".into(),
                    list_name: "Amateur & Sat".into(),
                    frequency_hz: 437_500_000,
                    bandwidth_hz: 12_500.0,
                    mode: DemodMode::Nfm,
                    user_custom: true,
                },
            ],
            preset_schema_version: 0,
            ..Default::default()
        };

        let needs_refresh = st.migrate_schema();
        assert!(needs_refresh);
        assert!(!st.lists.contains(&"Amateur & Sat".to_string()));
        assert!(st.lists.contains(&LIST_AMATEUR_RADIO.to_string()));
        assert!(st.lists.contains(&LIST_SATELLITES.to_string()));
        assert_eq!(st.selected_list, LIST_AMATEUR_RADIO);
        assert_eq!(st.bookmarks[0].list_name, LIST_AMATEUR_RADIO);
        assert_eq!(st.bookmarks[1].list_name, LIST_SATELLITES);
    }
}
