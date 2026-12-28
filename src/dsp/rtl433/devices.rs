//! Pure-Rust port of popular `merbanan/rtl_433/src/devices/*.c` ISM protocol decoders
//! across 315 / 433.92 / 868.3 / 915 MHz (OOK PPM, OOK PWM, OOK Manchester, and 2-FSK PCM).

use super::bitbuffer::{
    add_bytes, crc4, crc8, lfsr_digest8, parity8, reflect_nibbles, reverse8, BitBuffer,
};
use super::pulse::{slice_pulses, ModulationKind, PulseData, SlicerParams};
use super::terminal::IsmField;

pub struct DeviceDescriptor {
    pub name: &'static str,
    pub slicer: SlicerParams,
    pub decode_fn: fn(&BitBuffer) -> Option<Vec<IsmField>>,
}

pub const REGISTERED_DEVICES: &[DeviceDescriptor] = &[
    // 1. Rubicson / TFA 30.3197 / Solight TE44 / EMOS E0107T (CRC-8 poly 0x31 init 0x6c)
    DeviceDescriptor {
        name: "Rubicson, TFA 30.3197, Solight TE44, EMOS E0107T Temp Sensor",
        slicer: SlicerParams {
            modulation: ModulationKind::OokPpm,
            short_width_us: 1000.0,
            long_width_us: 2000.0,
            gap_limit_us: 3000.0,
            reset_limit_us: 4800.0,
            sync_width_us: 0.0,
            tolerance_us: 0.0,
        },
        decode_fn: decode_rubicson,
    },
    // 2. Nexus / FreeTec NC-7345 / Solight TE82S / TFA 30.3209
    DeviceDescriptor {
        name: "Nexus, FreeTec NC-7345, Solight TE82S, TFA 30.3209 Temp/Humidity",
        slicer: SlicerParams {
            modulation: ModulationKind::OokPpm,
            short_width_us: 1000.0,
            long_width_us: 2000.0,
            gap_limit_us: 3000.0,
            reset_limit_us: 5000.0,
            sync_width_us: 0.0,
            tolerance_us: 0.0,
        },
        decode_fn: decode_nexus,
    },
    // 3. Prologue / ThermoPro-TX2 / FreeTec NC-7104
    DeviceDescriptor {
        name: "Prologue, ThermoPro-TX2, FreeTec NC-7104 Temp/Humidity",
        slicer: SlicerParams {
            modulation: ModulationKind::OokPpm,
            short_width_us: 2000.0,
            long_width_us: 4000.0,
            gap_limit_us: 7000.0,
            reset_limit_us: 10000.0,
            sync_width_us: 0.0,
            tolerance_us: 0.0,
        },
        decode_fn: decode_prologue,
    },
    // 4. inFactory NC-3982 / nor-tec / GreenBlue (CRC-4 poly 0x13)
    DeviceDescriptor {
        name: "inFactory, nor-tec, FreeTec NC-3982 Temp/Humidity",
        slicer: SlicerParams {
            modulation: ModulationKind::OokPpm,
            short_width_us: 2000.0,
            long_width_us: 4000.0,
            gap_limit_us: 0.0,
            reset_limit_us: 5000.0,
            sync_width_us: 500.0,
            tolerance_us: 750.0,
        },
        decode_fn: decode_infactory,
    },
    // 5. TFA-Twin-Plus-30.3049 / Conrad KW9010 / Ea2 BL999 (LSB-reversed + nibble checksum)
    DeviceDescriptor {
        name: "TFA-Twin-Plus-30.3049, Conrad KW9010, Ea2 BL999",
        slicer: SlicerParams {
            modulation: ModulationKind::OokPpm,
            short_width_us: 2000.0,
            long_width_us: 4000.0,
            gap_limit_us: 6000.0,
            reset_limit_us: 10000.0,
            sync_width_us: 0.0,
            tolerance_us: 0.0,
        },
        decode_fn: decode_tfa_twin_plus,
    },
    // 6. Globaltronics GT-WT-02 / Auriol
    DeviceDescriptor {
        name: "Globaltronics GT-WT-02, Auriol Temp/Humidity",
        slicer: SlicerParams {
            modulation: ModulationKind::OokPpm,
            short_width_us: 2500.0,
            long_width_us: 5000.0,
            gap_limit_us: 8000.0,
            reset_limit_us: 12000.0,
            sync_width_us: 0.0,
            tolerance_us: 0.0,
        },
        decode_fn: decode_gt_wt_02,
    },
    // 7. Fine Offset WH2 / WH2A / WH5 / Telldus / TFA 30.3225 (OOK PWM, CRC-8 0x31)
    DeviceDescriptor {
        name: "Fine Offset Electronics WH2, WH5, Telldus Temp/Humidity",
        slicer: SlicerParams {
            modulation: ModulationKind::OokPwm,
            short_width_us: 500.0,
            long_width_us: 1500.0,
            gap_limit_us: 0.0,
            reset_limit_us: 1200.0,
            sync_width_us: 0.0,
            tolerance_us: 160.0,
        },
        decode_fn: decode_fineoffset_wh2,
    },
    // 8. LaCrosse TX / TechnoLine TX3 / TX4 / TX7 (OOK PWM, 44-bit BCD + parity)
    DeviceDescriptor {
        name: "LaCrosse TX, TechnoLine TX3/TX4/TX7 Temp/Humidity",
        slicer: SlicerParams {
            modulation: ModulationKind::OokPwm,
            short_width_us: 550.0,
            long_width_us: 1300.0,
            gap_limit_us: 0.0,
            reset_limit_us: 3000.0,
            sync_width_us: 0.0,
            tolerance_us: 220.0,
        },
        decode_fn: decode_lacrosse_tx,
    },
    // 9. AcuRite 592TXR / Tower & 609TXC (OOK PWM with sync pulse + parity/checksum)
    DeviceDescriptor {
        name: "Acurite 592TXR Tower, 06002M Temp/Humidity",
        slicer: SlicerParams {
            modulation: ModulationKind::OokPwm,
            short_width_us: 220.0,
            long_width_us: 400.0,
            gap_limit_us: 0.0,
            reset_limit_us: 1600.0,
            sync_width_us: 620.0,
            tolerance_us: 110.0,
        },
        decode_fn: decode_acurite_tower,
    },
    // 10. AcuRite 606TX Temperature Sensor (OOK PPM, LFSR-8 digest)
    DeviceDescriptor {
        name: "Acurite 606TX, Technoline TX960 Temperature Sensor",
        slicer: SlicerParams {
            modulation: ModulationKind::OokPpm,
            short_width_us: 2000.0,
            long_width_us: 4000.0,
            gap_limit_us: 7000.0,
            reset_limit_us: 10000.0,
            sync_width_us: 0.0,
            tolerance_us: 500.0,
        },
        decode_fn: decode_acurite_606,
    },
    // 11. Ambient Weather F007TH / TFA 30.3208.02 (OOK Manchester-Zerobit, LFSR-8 CRC)
    DeviceDescriptor {
        name: "Ambient Weather F007TH, TFA 30.3208.02 Thermo-Hygrometer",
        slicer: SlicerParams {
            modulation: ModulationKind::OokManchesterZerobit,
            short_width_us: 500.0,
            long_width_us: 0.0,
            gap_limit_us: 0.0,
            reset_limit_us: 2400.0,
            sync_width_us: 0.0,
            tolerance_us: 0.0,
        },
        decode_fn: decode_ambient_f007th,
    },
    // 12. Oregon Scientific v2.1 Weather Sensors (THGR122N / THN132N / BTHR968)
    DeviceDescriptor {
        name: "Oregon Scientific v2.1 Weather Sensor",
        slicer: SlicerParams {
            modulation: ModulationKind::OokManchesterZerobit,
            short_width_us: 440.0,
            long_width_us: 0.0,
            gap_limit_us: 0.0,
            reset_limit_us: 2400.0,
            sync_width_us: 0.0,
            tolerance_us: 0.0,
        },
        decode_fn: decode_oregon_v21,
    },
    // 13. Nexa / Kaku / HomeEasy / Proove Smart Plugs & Magnetic Sensors
    DeviceDescriptor {
        name: "Nexa, Kaku, HomeEasy, Proove Smart Switch/Sensor",
        slicer: SlicerParams {
            modulation: ModulationKind::OokPpm,
            short_width_us: 270.0,
            long_width_us: 1300.0,
            gap_limit_us: 1500.0,
            reset_limit_us: 2800.0,
            sync_width_us: 2650.0,
            tolerance_us: 200.0,
        },
        decode_fn: decode_nexa,
    },
    // 14. Chuango G5 / DWC-102 / PIR-900 Security Sensors
    DeviceDescriptor {
        name: "Chuango Security Technology (G5 / DWC-102 / PIR-900)",
        slicer: SlicerParams {
            modulation: ModulationKind::OokPwm,
            short_width_us: 568.0,
            long_width_us: 1704.0,
            gap_limit_us: 1800.0,
            reset_limit_us: 20000.0,
            sync_width_us: 0.0,
            tolerance_us: 160.0,
        },
        decode_fn: decode_chuango,
    },
    // 15. Generic Remote SC226x / EV1527 / PT2262 Keyfobs & Doorbells
    DeviceDescriptor {
        name: "Generic Remote SC226x / EV1527 / PT2262",
        slicer: SlicerParams {
            modulation: ModulationKind::OokPwm,
            short_width_us: 450.0,
            long_width_us: 1380.0,
            gap_limit_us: 1800.0,
            reset_limit_us: 18000.0,
            sync_width_us: 0.0,
            tolerance_us: 210.0,
        },
        decode_fn: decode_generic_remote,
    },
    // 16. Fine Offset / Ecowitt / Froggit WH24 / WH65B / WS69 Weather Station (2-FSK PCM 58 us)
    DeviceDescriptor {
        name: "Fine Offset / Ecowitt WH24, WH65B, WS69, Misol WS2320 (FSK)",
        slicer: SlicerParams {
            modulation: ModulationKind::FskPcm,
            short_width_us: 58.0,
            long_width_us: 58.0,
            gap_limit_us: 0.0,
            reset_limit_us: 20000.0,
            sync_width_us: 0.0,
            tolerance_us: 18.0,
        },
        decode_fn: decode_fineoffset_wh24_fsk,
    },
    // 17. Bresser Weather Center 5-in-1 (2-FSK PCM 124 us)
    DeviceDescriptor {
        name: "Bresser Weather Center 5-in-1 / Pro Rain Gauge (FSK)",
        slicer: SlicerParams {
            modulation: ModulationKind::FskPcm,
            short_width_us: 124.0,
            long_width_us: 124.0,
            gap_limit_us: 0.0,
            reset_limit_us: 25000.0,
            sync_width_us: 0.0,
            tolerance_us: 32.0,
        },
        decode_fn: decode_bresser_5in1_fsk,
    },
    // 18. Renault / Dacia Tire Pressure Monitoring System TPMS (2-FSK PCM 52 us Manchester)
    DeviceDescriptor {
        name: "Renault / Dacia TPMS Tire Pressure Sensor (FSK)",
        slicer: SlicerParams {
            modulation: ModulationKind::FskPcm,
            short_width_us: 52.0,
            long_width_us: 52.0,
            gap_limit_us: 0.0,
            reset_limit_us: 5000.0,
            sync_width_us: 0.0,
            tolerance_us: 16.0,
        },
        decode_fn: decode_tpms_renault_fsk,
    },
];

/// Runs all registered `rtl_433` decoders against a detected `PulseData` burst.
/// Returns the first validated `(modulation_tag, fields)` match, or optionally an `-A` Pulse Analyzer record.
pub fn run_all_decoders(
    pulses: &PulseData,
    pulse_analyzer_fallback: bool,
) -> Option<(&'static str, Vec<IsmField>)> {
    for dev in REGISTERED_DEVICES {
        if dev.slicer.modulation.is_fsk() != pulses.is_fsk {
            continue;
        }
        let mut matched: Option<Vec<IsmField>> = None;
        slice_pulses(pulses, &dev.slicer, |bb| {
            if matched.is_none() {
                matched = (dev.decode_fn)(bb);
            }
        });
        if let Some(fields) = matched {
            return Some((dev.slicer.modulation.short_tag(), fields));
        }
    }

    if pulse_analyzer_fallback && pulses.num_pulses() >= 18 {
        return analyze_unknown_pulses(pulses);
    }

    None
}

// ---------------------------------------------------------------------------
// Individual `merbanan/rtl_433` Protocol Implementations
// ---------------------------------------------------------------------------

fn decode_rubicson(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    let r = bb.find_repeated_row(3, 36).or_else(|| {
        (0..bb.num_rows).find(|&row| bb.bits_per_row[row] == 36)
    })?;
    if bb.bits_per_row[r] > 37 {
        return None;
    }
    let b = &bb.bb[r];
    if (b[3] & 0xF0) != 0xF0 {
        return None;
    }
    let tmp = [
        b[0],
        b[1],
        b[2],
        b[3] & 0xF0,
        ((b[3] & 0x0F) << 4) | ((b[4] & 0xF0) >> 4),
    ];
    if crc8(&tmp, 0x31, 0x6c) != 0 {
        return None;
    }

    let id = b[0] as i64;
    let battery_ok = i64::from((b[1] & 0x80) != 0);
    let channel = (((b[1] & 0x30) >> 4) + 1) as i64;
    let temp_raw = ((((b[1] as u16) << 12) | ((b[2] as u16) << 4)) as i16) >> 4;
    let temp_c = (temp_raw as f64) * 0.1;
    if !(-50.0..=70.0).contains(&temp_c) {
        return None;
    }

    Some(vec![
        IsmField::str("model", "", "Rubicson-Temperature"),
        IsmField::int("id", "House Code", id),
        IsmField::int("channel", "Channel", channel),
        IsmField::int("battery_ok", "Battery", battery_ok),
        IsmField::float_fmt("temperature_C", "Temperature", temp_c, format!("{temp_c:.1} C")),
        IsmField::str("mic", "Integrity", "CRC"),
    ])
}

fn decode_nexus(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    let r = bb.find_repeated_row(3, 36)?;
    if bb.bits_per_row[r] > 37 {
        return None;
    }
    let b = &bb.bb[r];
    if (b[3] & 0xF0) != 0xF0 || (b[1] & 0x30) == 0x30 {
        return None;
    }
    if (b[0] == 0 && b[2] == 0 && b[3] == 0) || (b[0] == 0xFF && b[2] == 0xFF && b[3] == 0xFF) {
        return None;
    }
    let crc_in = [
        b[0],
        b[1],
        b[2],
        b[3] & 0xF0,
        ((b[3] & 0x0F) << 4) | ((b[4] & 0xF0) >> 4),
    ];
    if crc8(&crc_in, 0x31, 0x6c) == 0 {
        return None; // Handled by Rubicson
    }

    let id = b[0] as i64;
    let battery_ok = i64::from((b[1] & 0x80) != 0);
    let channel = (((b[1] & 0x30) >> 4) + 1) as i64;
    let temp_raw = ((((b[1] as u16) << 12) | ((b[2] as u16) << 4)) as i16) >> 4;
    let temp_c = (temp_raw as f64) * 0.1;
    let humidity = (((b[3] & 0x0F) << 4) | (b[4] >> 4)) as i64;
    if !(-50.0..=70.0).contains(&temp_c) || humidity > 100 {
        return None;
    }

    let mut fields = vec![
        IsmField::str("model", "", "Nexus-TH"),
        IsmField::int("id", "House Code", id),
        IsmField::int("channel", "Channel", channel),
        IsmField::int("battery_ok", "Battery", battery_ok),
        IsmField::float_fmt("temperature_C", "Temperature", temp_c, format!("{temp_c:.1} C")),
    ];
    if humidity > 0 {
        fields.push(IsmField::float_fmt(
            "humidity",
            "Humidity",
            humidity as f64,
            format!("{humidity} %"),
        ));
    }
    Some(fields)
}

fn decode_prologue(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    if bb.bits_per_row[0] > 0 && bb.bits_per_row[0] <= 8 {
        return None;
    }
    let r = bb.find_repeated_row(3, 36)?;
    if bb.bits_per_row[r] > 37 {
        return None;
    }
    let b = &bb.bb[r];
    if (b[0] & 0xF0) != 0x90 && (b[0] & 0xF0) != 0x50 {
        return None;
    }

    let subtype = (b[0] >> 4) as i64;
    let id = ((((b[0] & 0x0F) << 4) | ((b[1] & 0xF0) >> 4)) as i64).max(0);
    let battery_ok = i64::from((b[1] & 0x08) != 0);
    let button = ((b[1] & 0x04) >> 2) as i64;
    let channel = ((b[1] & 0x03) + 1) as i64;
    let temp_raw = ((((b[2] as u16) << 8) | ((b[3] & 0xF0) as u16)) as i16) >> 4;
    let temp_c = (temp_raw as f64) * 0.1;
    let humidity = (((b[3] & 0x0F) << 4) | (b[4] >> 4)) as i64;
    if !(-50.0..=70.0).contains(&temp_c) {
        return None;
    }

    let mut fields = vec![
        IsmField::str("model", "", "Prologue-TH"),
        IsmField::int("id", "", id),
        IsmField::int("subtype", "Subtype", subtype),
        IsmField::int("channel", "Channel", channel),
        IsmField::int("battery_ok", "Battery", battery_ok),
        IsmField::float_fmt("temperature_C", "Temperature", temp_c, format!("{temp_c:.1} C")),
    ];
    if humidity != 0xCC && (1..=100).contains(&humidity) {
        fields.push(IsmField::float_fmt(
            "humidity",
            "Humidity",
            humidity as f64,
            format!("{humidity} %"),
        ));
    }
    fields.push(IsmField::int("button", "Button", button));
    Some(fields)
}

fn decode_infactory(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    for r in 0..bb.num_rows {
        let bits = bb.bits_per_row[r];
        if !matches!(bits, 40..=42) {
            continue;
        }
        let b = &bb.bb[r];
        let channel = (b[4] & 0x03) as i64;
        if channel == 0 {
            continue;
        }
        let mut msg = [b[0], b[1], b[2], b[3], b[4]];
        let msg_crc = msg[1] >> 4;
        msg[1] = (msg[1] & 0x0F) | ((msg[4] & 0x0F) << 4);
        let calc_crc = crc4(&msg[0..4], 0x13, 0) ^ (msg[4] >> 4);
        if calc_crc != msg_crc {
            continue;
        }

        let id = b[0] as i64;
        let button = ((b[1] >> 3) & 1) as i64;
        let battery_low = ((b[1] >> 2) & 1) != 0;
        let temp_raw = ((b[2] as i32) << 4) | ((b[3] >> 4) as i32);
        let hum_hi = (b[3] & 0x0F) as i64;
        let hum_lo = (b[4] >> 4) as i64;
        let humidity = hum_hi * 10 + hum_lo;
        let temp_f = (temp_raw - 900) as f64 * 0.1;
        let temp_c = (temp_f - 32.0) * (5.0 / 9.0);

        if hum_lo > 9 || !(10..=100).contains(&humidity) || !(-40.0..=158.0).contains(&temp_f) {
            continue;
        }

        return Some(vec![
            IsmField::str("model", "", "inFactory-TH"),
            IsmField::int("id", "ID", id),
            IsmField::int("channel", "Channel", channel),
            IsmField::int("battery_ok", "Battery", i64::from(!battery_low)),
            IsmField::float_fmt("temperature_C", "Temperature", temp_c, format!("{temp_c:.1} C")),
            IsmField::float_fmt(
                "humidity",
                "Humidity",
                humidity as f64,
                format!("{humidity} %"),
            ),
            IsmField::int("button", "Button", button),
            IsmField::str("mic", "Integrity", "CRC"),
        ]);
    }
    None
}

fn decode_tfa_twin_plus(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    let r = bb.find_repeated_row(2, 36)?;
    if bb.bits_per_row[r] != 36 {
        return None;
    }
    let b = &bb.bb[r];
    if (b[0] | b[1] | b[2] | b[3] | b[4]) == 0 {
        return None;
    }
    let rb = [
        reverse8(b[0]),
        reverse8(b[1]),
        reverse8(b[2]),
        reverse8(b[3]),
        reverse8(b[4]),
    ];
    let sum_nibbles = (rb[0] >> 4)
        + (rb[0] & 0x0F)
        + (rb[1] >> 4)
        + (rb[1] & 0x0F)
        + (rb[2] >> 4)
        + (rb[2] & 0x0F)
        + (rb[3] >> 4)
        + (rb[3] & 0x0F);
    if (rb[4] & 0x0F) != (sum_nibbles & 0x0F) {
        return None;
    }

    let neg = (b[2] & 0x07) != 0;
    let temp = (((rb[2] & 0x1F) as i32) << 4) | ((rb[1] >> 4) as i32);
    let temp_c = (if neg { -((1 << 9) - temp) } else { temp }) as f64 * 0.1;
    let humidity = ((rb[3] & 0x7F) as i64) - 28;
    let sensor_id = ((rb[0] & 0x0F) | ((rb[0] & 0xC0) >> 2)) as i64;
    let battery_low = (b[1] >> 7) != 0;
    let channel = (((b[0] >> 2) & 0x03) + 1) as i64;

    if !(-45.0..=70.0).contains(&temp_c) || !(0..=100).contains(&humidity) {
        return None;
    }

    Some(vec![
        IsmField::str("model", "", "TFA-TwinPlus"),
        IsmField::int("id", "Id", sensor_id),
        IsmField::int("channel", "Channel", channel),
        IsmField::int("battery_ok", "Battery", i64::from(!battery_low)),
        IsmField::float_fmt("temperature_C", "Temperature", temp_c, format!("{temp_c:.1} C")),
        IsmField::float_fmt(
            "humidity",
            "Humidity",
            humidity as f64,
            format!("{humidity} %"),
        ),
        IsmField::str("mic", "Integrity", "CHECKSUM"),
    ])
}

fn decode_gt_wt_02(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    for r in 0..bb.num_rows {
        let mut shifted = [0u8; 5];
        let b: &[u8] = if bb.bits_per_row[r] == 39 {
            bb.extract_bytes(r, 2, &mut shifted, 37);
            &shifted
        } else if bb.bits_per_row[r] == 37 {
            &bb.bb[r][0..5]
        } else {
            continue;
        };

        if (b[0] | b[1] | b[2] | b[3] | b[4]) == 0 {
            continue;
        }
        let sum_nibbles = (b[0] >> 4)
            + (b[0] & 0x0F)
            + (b[1] >> 4)
            + (b[1] & 0x0F)
            + (b[2] >> 4)
            + (b[2] & 0x0F)
            + (b[3] >> 4)
            + (b[3] & 0x0E);
        let checksum = ((b[3] & 1) << 5) + (b[4] >> 3);
        if (sum_nibbles & 0x3F) != checksum {
            continue;
        }

        let id = b[0] as i64;
        let battery_low = ((b[1] >> 7) & 1) != 0;
        let button = ((b[1] >> 6) & 1) as i64;
        let channel = ((b[1] >> 4) & 3) as i64;
        if channel > 2 {
            continue;
        }
        let temp_raw = (((((b[1] & 0x0F) as u16) << 12) | ((b[2] as u16) << 4)) as i16) >> 4;
        let temp_c = (temp_raw as f64) * 0.1;
        if !(-25.0..=65.0).contains(&temp_c) {
            continue;
        }
        let hum_raw = (b[3] >> 1) as i64;
        let humidity = match hum_raw {
            10 => 0,
            110 => 100,
            20..=95 => hum_raw,
            _ => continue,
        };

        return Some(vec![
            IsmField::str("model", "", "GT-WT02"),
            IsmField::int("id", "ID Code", id),
            IsmField::int("channel", "Channel", channel + 1),
            IsmField::int("battery_ok", "Battery", i64::from(!battery_low)),
            IsmField::float_fmt("temperature_C", "Temperature", temp_c, format!("{temp_c:.1} C")),
            IsmField::float_fmt(
                "humidity",
                "Humidity",
                humidity as f64,
                format!("{humidity} %"),
            ),
            IsmField::int("button", "Button", button),
            IsmField::str("mic", "Integrity", "CHECKSUM"),
        ]);
    }
    None
}

fn decode_fineoffset_wh2(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    for r in 0..bb.num_rows {
        let bits = bb.bits_per_row[r];
        let row = &bb.bb[r];
        let mut b = [0u8; 6];
        let (model_name, is_wh5_offset, is_tfa303225) = if bits == 48 && row[0] == 0xFF {
            bb.extract_bytes(r, 8, &mut b, 40);
            ("Fineoffset-WH2", false, false)
        } else if bits == 55 && row[0] == 0xFE {
            bb.extract_bytes(r, 7, &mut b, 48);
            if b[3] == 0xFF {
                ("TFA-303225", true, true)
            } else {
                ("Fineoffset-WH2A", false, false)
            }
        } else if bits == 47 && row[0] == 0xFE {
            bb.extract_bytes(r, 7, &mut b, 40);
            ("Fineoffset-WH5", true, false)
        } else if bits == 49 && row[0] == 0xFF && (row[1] & 0x80) == 0x80 {
            bb.extract_bytes(r, 9, &mut b, 40);
            ("Fineoffset-Telldus", false, false)
        } else {
            continue;
        };

        if b[4] != crc8(&b[0..4], 0x31, 0) {
            continue;
        }
        if is_tfa303225 && ((add_bytes(&b[0..5]) & 0xFF) as u8) != b[5] {
            continue;
        }
        if (b[0] >> 4) != 0x04 {
            continue;
        }

        let id = (((b[0] & 0x0F) << 4) | ((b[1] & 0xF0) >> 4)) as i64;
        let mut temp_raw = (((b[1] & 0x0F) as i32) << 8) | (b[2] as i32);
        let mut low_batt = false;
        if is_tfa303225 {
            low_batt = (temp_raw & 0x800) != 0;
            temp_raw = (temp_raw & 0x7FF) - 400;
        } else if is_wh5_offset {
            temp_raw -= 400;
        } else if (temp_raw & 0x800) != 0 {
            temp_raw = -(temp_raw & 0x7FF);
        }
        let temp_c = (temp_raw as f64) * 0.1;
        if !(-45.0..=65.0).contains(&temp_c) {
            continue;
        }
        let humidity = b[3] as i64;

        let mut fields = vec![
            IsmField::str("model", "", model_name),
            IsmField::int("id", "ID", id),
        ];
        if is_tfa303225 {
            fields.push(IsmField::int("battery_ok", "Battery", i64::from(!low_batt)));
        }
        fields.push(IsmField::float_fmt(
            "temperature_C",
            "Temperature",
            temp_c,
            format!("{temp_c:.1} C"),
        ));
        if humidity <= 100 {
            fields.push(IsmField::float_fmt(
                "humidity",
                "Humidity",
                humidity as f64,
                format!("{humidity} %"),
            ));
        }
        fields.push(IsmField::str("mic", "Integrity", "CRC"));
        return Some(fields);
    }
    None
}

fn decode_lacrosse_tx(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    for r in 0..bb.num_rows {
        let row_bits = bb.bits_per_row[r] as usize;
        if row_bits < 44 {
            continue;
        }
        // Search for `0000 1010` (0x0A) start byte
        let pos = bb.search(r, 0, &[0x0A], 8);
        if pos + 44 > row_bits {
            continue;
        }
        let mut buf = [0u8; 6];
        bb.extract_bytes(r, pos, &mut buf, 44);

        let mut nyb = [0u8; 11];
        for i in 0..11 {
            nyb[i] = if i % 2 == 0 {
                buf[i / 2] >> 4
            } else {
                buf[i / 2] & 0x0F
            };
        }
        if nyb[0] != 0x0 || nyb[1] != 0xA {
            continue;
        }
        // Checksum: nibble 10 == sum of nibbles 0..10 mod 16
        let sum: u8 = nyb[0..10].iter().copied().sum();
        if (sum & 0x0F) != nyb[10] {
            continue;
        }
        // Redundancy check: nibbles 5,6 must equal nibbles 8,9
        if nyb[5] != nyb[8] || nyb[6] != nyb[9] {
            continue;
        }
        // Even parity check over sensor ID + data bits
        let sensor_id = (((nyb[3] << 3) | (nyb[4] >> 1)) & 0x7F) as i64;
        let parity_bit = nyb[4] & 1;
        let data_parity = (nyb[5].count_ones() + nyb[6].count_ones() + nyb[7].count_ones()) as u8 & 1;
        if parity_bit != data_parity {
            continue;
        }
        if nyb[5] > 9 || nyb[6] > 9 || nyb[7] > 9 {
            continue;
        }

        let msg_val = (nyb[5] as f64) * 10.0 + (nyb[6] as f64) + (nyb[7] as f64) * 0.1;
        let msg_type = nyb[2];
        let mut fields = vec![
            IsmField::str("model", "", "LaCrosse-TX"),
            IsmField::int("id", "", sensor_id),
        ];
        if msg_type == 0x00 {
            let temp_c = msg_val - 50.0;
            if !(-45.0..=70.0).contains(&temp_c) {
                continue;
            }
            fields.push(IsmField::float_fmt(
                "temperature_C",
                "Temperature",
                temp_c,
                format!("{temp_c:.1} C"),
            ));
        } else if msg_type == 0x0E {
            if !(1.0..=100.0).contains(&msg_val) {
                continue;
            }
            fields.push(IsmField::float_fmt(
                "humidity",
                "Humidity",
                msg_val,
                format!("{msg_val:.1} %"),
            ));
        } else {
            continue;
        }
        fields.push(IsmField::str("mic", "Integrity", "PARITY"));
        return Some(fields);
    }
    None
}

fn decode_acurite_tower(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    for r in 0..bb.num_rows {
        if bb.bits_per_row[r] != 56 {
            continue;
        }
        let b = &bb.bb[r][0..7];
        if b.iter().all(|&x| x == 0) {
            continue;
        }
        // Bytes 0..6 carry even parity in bit 7, byte 6 is modulo-256 sum of bytes 0..6
        let sum: u8 = b[0..6].iter().fold(0u8, |acc, &x| acc.wrapping_add(x));
        if sum != b[6] {
            continue;
        }
        if (2..6).any(|idx| parity8(b[idx]) != 0) {
            continue;
        }

        let ch_str = match b[0] >> 6 {
            3 => "A",
            2 => "B",
            0 => "C",
            _ => continue,
        };
        let id = ((((b[0] & 0x3F) as i64) << 8) | (b[1] as i64)).max(0);
        let battery_ok = i64::from((b[2] & 0x40) != 0);
        let humidity = (b[3] & 0x7F) as i64;
        if humidity > 100 && humidity != 127 {
            continue;
        }
        let temp_raw = (((b[4] & 0x7F) as i32) << 7) | ((b[5] & 0x7F) as i32);
        let temp_c = (temp_raw - 1000) as f64 * 0.1;
        if !(-40.0..=70.0).contains(&temp_c) {
            continue;
        }

        let mut fields = vec![
            IsmField::str("model", "", "Acurite-Tower"),
            IsmField::int("id", "", id),
            IsmField::str("channel", "Channel", ch_str),
            IsmField::int("battery_ok", "Battery", battery_ok),
            IsmField::float_fmt("temperature_C", "Temperature", temp_c, format!("{temp_c:.1} C")),
        ];
        if humidity <= 100 {
            fields.push(IsmField::float_fmt(
                "humidity",
                "Humidity",
                humidity as f64,
                format!("{humidity} %"),
            ));
        }
        fields.push(IsmField::str("mic", "Integrity", "CHECKSUM"));
        return Some(fields);
    }
    None
}

fn decode_acurite_606(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    let r = bb.find_repeated_row(2, 32)?;
    if bb.bits_per_row[r] > 33 {
        return None;
    }
    let b = &bb.bb[r][0..4];
    if (b[0] | b[1] | b[2] | b[3]) == 0 {
        return None;
    }
    if lfsr_digest8(&b[0..3], 0x98, 0xF1) != b[3] {
        return None;
    }
    let id = b[0] as i64;
    let battery_ok = i64::from((b[1] & 0x80) == 0);
    let temp_raw = (((((b[1] & 0x0F) as u16) << 12) | ((b[2] as u16) << 4)) as i16) >> 4;
    let temp_c = (temp_raw as f64) * 0.1;
    if !(-50.0..=70.0).contains(&temp_c) {
        return None;
    }

    Some(vec![
        IsmField::str("model", "", "Acurite-606TX"),
        IsmField::int("id", "", id),
        IsmField::int("battery_ok", "Battery", battery_ok),
        IsmField::float_fmt("temperature_C", "Temperature", temp_c, format!("{temp_c:.1} C")),
        IsmField::str("mic", "Integrity", "CRC"),
    ])
}

fn decode_ambient_f007th(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    for r in 0..bb.num_rows {
        let row_bits = bb.bits_per_row[r] as usize;
        for pat in [[0x01u8, 0x45], [0xFDu8, 0x45]] {
            let mut pos = 0usize;
            while pos + 56 <= row_bits {
                let found = bb.search(r, pos, &pat, 12);
                if found + 8 + 48 > row_bits {
                    break;
                }
                let mut b = [0u8; 6];
                bb.extract_bytes(r, found + 8, &mut b, 48);

                let expected = lfsr_digest8(&b[0..5], 0x98, 0x3e) ^ 0x64;
                if expected == b[5] {
                    let id = b[1] as i64;
                    let battery_low = (b[2] & 0x80) != 0;
                    let channel = (((b[2] & 0x70) >> 4) + 1) as i64;
                    let temp_raw = (((b[2] & 0x0F) as i32) << 8) | (b[3] as i32);
                    let temp_f = (temp_raw - 400) as f64 * 0.1;
                    let temp_c = (temp_f - 32.0) * (5.0 / 9.0);
                    let humidity = b[4] as i64;

                    if (1..=8).contains(&channel)
                        && humidity <= 100
                        && (-40.0..=158.0).contains(&temp_f)
                    {
                        return Some(vec![
                            IsmField::str("model", "", "Ambientweather-F007TH"),
                            IsmField::int("id", "House Code", id),
                            IsmField::int("channel", "Channel", channel),
                            IsmField::int("battery_ok", "Battery", i64::from(!battery_low)),
                            IsmField::float_fmt(
                                "temperature_C",
                                "Temperature",
                                temp_c,
                                format!("{temp_c:.1} C"),
                            ),
                            IsmField::float_fmt(
                                "humidity",
                                "Humidity",
                                humidity as f64,
                                format!("{humidity} %"),
                            ),
                            IsmField::str("mic", "Integrity", "CRC"),
                        ]);
                    }
                }
                pos = found + 12;
            }
        }
    }
    None
}

fn decode_oregon_v21(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    for r in 0..bb.num_rows {
        let row_bits = bb.bits_per_row[r] as usize;
        if row_bits < 136 {
            continue;
        }
        // Oregon v2.1 sends each bit twice (inverted then true); search for sync nibble pattern `0x55, 0x99`
        let found = bb.search(r, 0, &[0x55, 0x99], 16);
        if found + 16 + 128 > row_bits {
            continue;
        }
        let mut msg = [0u8; 9];
        let mut valid = true;
        for bit_idx in 0..64 {
            let p = found + 16 + bit_idx * 2;
            let b0 = bb.bit_at(r, p);
            let b1 = bb.bit_at(r, p + 1);
            if b0 == b1 {
                valid = false;
                break;
            }
            if b1 != 0 {
                msg[bit_idx / 8] |= 1 << (7 - (bit_idx % 8));
            }
        }
        if !valid {
            continue;
        }
        reflect_nibbles(&mut msg[0..8]);
        let sensor_id = ((msg[0] as u16) << 8) | (msg[1] as u16);
        // Common Oregon Scientific THGR122N (0x1D20), THGR810 (0xF824), THN132N (0xEC40)
        if !matches!(sensor_id, 0x1D20 | 0xF824 | 0xF8B4 | 0xEC40 | 0xC844) {
            continue;
        }
        let has_hum = sensor_id != 0xEC40 && sensor_id != 0xC844;
        let chk_nibbles = if has_hum { 15 } else { 12 };
        let mut sum: u8 = 0;
        for n in 0..chk_nibbles {
            let nib = if n % 2 == 0 {
                msg[n / 2] >> 4
            } else {
                msg[n / 2] & 0x0F
            };
            sum = sum.wrapping_add(nib);
        }
        let rx_chk = if has_hum {
            ((msg[8] >> 4) << 4) | (msg[7] & 0x0F)
        } else {
            ((msg[6] & 0x0F) << 4) | (msg[6] >> 4)
        };
        if sum != rx_chk {
            continue;
        }

        let ch_raw = (msg[2] >> 4) & 0x07;
        let channel = match ch_raw {
            1 => 1,
            2 => 2,
            4 => 3,
            x => x as i64,
        };
        let id = msg[3] as i64;
        let battery_low = (msg[4] & 0x04) != 0;
        let d0 = (msg[4] >> 4) as i32;
        let d1 = (msg[5] & 0x0F) as i32;
        let d2 = (msg[5] >> 4) as i32;
        if d0 > 9 || d1 > 9 || d2 > 9 {
            continue;
        }
        let mut temp_c = (d2 * 100 + d1 * 10 + d0) as f64 * 0.1;
        if (msg[6] >> 4) != 0 {
            temp_c = -temp_c;
        }

        let mut fields = vec![
            IsmField::str("model", "", "Oregon-v2.1"),
            IsmField::int("id", "House Code", id),
            IsmField::int("channel", "Channel", channel),
            IsmField::int("battery_ok", "Battery", i64::from(!battery_low)),
            IsmField::float_fmt("temperature_C", "Temperature", temp_c, format!("{temp_c:.1} C")),
        ];
        if has_hum {
            let h0 = (msg[6] & 0x0F) as i64;
            let h1 = (msg[7] >> 4) as i64;
            if h0 <= 9 && h1 <= 9 {
                let hum = h1 * 10 + h0;
                fields.push(IsmField::float_fmt(
                    "humidity",
                    "Humidity",
                    hum as f64,
                    format!("{hum} %"),
                ));
            }
        }
        fields.push(IsmField::str("mic", "Integrity", "CHECKSUM"));
        return Some(fields);
    }
    None
}

fn decode_nexa(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    for r in 0..bb.num_rows {
        if bb.syncs_before_row[r] == 0 {
            continue;
        }
        let bits = bb.bits_per_row[r];
        if bits != 64 && bits != 72 {
            continue;
        }
        let mut databits = BitBuffer::new();
        let pos = bb.manchester_decode(r, 0, &mut databits, 80);
        if pos != 64 && pos != 72 {
            continue;
        }
        databits.invert();
        let b = &databits.bb[0];
        let id = (((b[0] as i64) << 18)
            | ((b[1] as i64) << 10)
            | ((b[2] as i64) << 2)
            | ((b[3] >> 6) as i64))
            .max(0);
        if id == 0 {
            continue;
        }
        let group_cmd = ((b[3] >> 5) & 1) as i64;
        let on_bit = ((b[3] >> 4) & 1) != 0;
        let channel = (((b[3] >> 2) & 0x03) ^ 0x03) as i64 + 1;
        let unit = ((b[3] & 0x03) ^ 0x03) as i64 + 1;

        return Some(vec![
            IsmField::str("model", "", "Nexa-Security"),
            IsmField::int("id", "House Code", id),
            IsmField::int("channel", "Channel", channel),
            IsmField::str("state", "State", if on_bit { "ON" } else { "OFF" }),
            IsmField::int("unit", "Unit", unit),
            IsmField::int("group", "Group", group_cmd),
        ]);
    }
    None
}

fn decode_chuango(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    // Require >= 2 identical 25-bit frames in the burst to eliminate single-frame noise false positives
    let r = bb.find_repeated_row(2, 25)?;
    if bb.bits_per_row[r] != 25 {
        return None;
    }
    let raw = &bb.bb[r];
    let b0 = !raw[0];
    let b1 = !raw[1];
    let b2 = !raw[2];
    if (raw[3] & 0x80) == 0 || (b0 == 0 && b1 == 0 && (b2 & 0xF0) == 0) {
        return None;
    }
    let id = (((b0 as i64) << 12) | ((b1 as i64) << 4) | ((b2 >> 4) as i64)).max(1);
    let cmd = (b2 & 0x0F) as i64;
    let cmd_str = match cmd {
        0xD => "Low Battery",
        0xC => "Closing",
        0xB => "24H Zone",
        0xA => "Single Delay Zone",
        0x8 => "Arm",
        0x7 => "Normal Zone",
        0x6 => "Home Mode Zone",
        0x5 => "On",
        0x4 => "Home Mode",
        0x3 => "Tamper",
        0x2 => "Alarm",
        0x1 => "Disarm",
        0x0 => "Test",
        _ => return None,
    };

    Some(vec![
        IsmField::str("model", "", "Chuango-Security"),
        IsmField::int("id", "ID", id),
        IsmField::str("cmd", "CMD", cmd_str),
        IsmField::int("cmd_id", "CMD_ID", cmd),
    ])
}

fn decode_generic_remote(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    let r = bb.find_repeated_row(2, 25)?;
    if bb.bits_per_row[r] != 25 {
        return None;
    }
    let raw = &bb.bb[r];
    let b0 = !raw[0];
    let b1 = !raw[1];
    let b2 = !raw[2];
    if (raw[3] & 0x80) == 0 || (b0 == 0 && b1 == 0) || b2 == 0 {
        return None;
    }
    let id_16b = (((b0 as i64) << 8) | (b1 as i64)).max(1);
    let cmd_8b = b2 as i64;
    let full = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);

    let mut tristate = String::with_capacity(12);
    for shift in (0..=22).rev().step_by(2) {
        let ch = match (full >> shift) & 0x03 {
            0x00 => '0',
            0x01 => 'Z',
            0x02 => 'X',
            _ => '1',
        };
        tristate.push(ch);
    }

    Some(vec![
        IsmField::str("model", "", "Generic-Remote"),
        IsmField::int("id", "House Code", id_16b),
        IsmField::int("cmd", "Command", cmd_8b),
        IsmField::str("tristate", "Tri-State", tristate),
    ])
}

fn decode_fineoffset_wh24_fsk(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    for r in 0..bb.num_rows {
        let row_bits = bb.bits_per_row[r] as usize;
        if row_bits < 160 {
            continue;
        }
        // Preamble `0xAA` followed by sync word `0x2D, 0xD4` and family byte `0x24`
        let pos = bb.search(r, 0, &[0xAA, 0x2D, 0xD4], 24);
        if pos + 24 + 17 * 8 > row_bits {
            continue;
        }
        let mut b = [0u8; 17];
        bb.extract_bytes(r, pos + 24, &mut b, 17 * 8);
        if b[0] != 0x24 {
            continue;
        }
        if crc8(&b[0..15], 0x31, 0) != b[15] {
            continue;
        }
        let sum: u8 = b[0..16].iter().fold(0u8, |acc, &x| acc.wrapping_add(x));
        if sum != b[16] {
            continue;
        }

        let id = b[1] as i64;
        let wind_dir = ((b[2] as i64) | (((b[3] & 0x80) as i64) << 1)).clamp(0, 360);
        let battery_low = (b[3] & 0x08) != 0;
        let temp_raw = (((b[3] & 0x07) as i32) << 8) | (b[4] as i32);
        let temp_c = (temp_raw - 400) as f64 * 0.1;
        let humidity = b[5] as i64;
        let wind_raw = ((b[6] as i32) | (((b[3] & 0x10) as i32) << 4)) as f64;
        let wind_avg_ms = wind_raw * 0.125 * 1.12;
        let gust_ms = (b[7] as f64) * 1.12;
        let rain_raw = (((b[8] as u16) << 8) | (b[9] as u16)) as f64;
        let rain_mm = rain_raw * 0.3;

        if !(-45.0..=70.0).contains(&temp_c) || humidity > 100 {
            continue;
        }

        return Some(vec![
            IsmField::str("model", "", "Fineoffset-WH65B"),
            IsmField::int("id", "ID", id),
            IsmField::int("battery_ok", "Battery", i64::from(!battery_low)),
            IsmField::float_fmt("temperature_C", "Temperature", temp_c, format!("{temp_c:.1} C")),
            IsmField::float_fmt(
                "humidity",
                "Humidity",
                humidity as f64,
                format!("{humidity} %"),
            ),
            IsmField::int("wind_dir_deg", "Wind Dir", wind_dir),
            IsmField::float_fmt(
                "wind_avg_m_s",
                "Wind Speed",
                wind_avg_ms,
                format!("{wind_avg_ms:.1} m/s"),
            ),
            IsmField::float_fmt("wind_max_m_s", "Wind Gust", gust_ms, format!("{gust_ms:.1} m/s")),
            IsmField::float_fmt("rain_mm", "Total Rain", rain_mm, format!("{rain_mm:.1} mm")),
            IsmField::str("mic", "Integrity", "CRC"),
        ]);
    }
    None
}

fn decode_bresser_5in1_fsk(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    let preamble = [0xEA, 0xEC, 0x7F, 0xEB, 0x5F];
    let std_sync = [0xAA, 0xAA, 0x2D, 0xD4];
    for r in 0..bb.num_rows {
        let row_bits = bb.bits_per_row[r] as usize;
        if row_bits < 240 {
            continue;
        }
        let (pos, hdr_bits) = {
            let p1 = bb.search(r, 0, &std_sync, 32);
            if p1 + 32 + 26 * 8 <= row_bits {
                (p1, 32)
            } else {
                let p2 = bb.search(r, 0, &preamble, 40);
                if p2 + 40 + 26 * 8 <= row_bits {
                    (p2, 40)
                } else {
                    continue;
                }
            }
        };

        let mut msg = [0u8; 26];
        bb.extract_bytes(r, pos + hdr_bits, &mut msg, 26 * 8);
        // First 13 bytes must be bitwise inverse of last 13 bytes
        if (0..13).any(|col| (msg[col] ^ msg[col + 13]) != 0xFF) {
            continue;
        }
        // Popcount checksum in msg[13]
        let bit_sum: u32 = msg[14..26].iter().map(|x| x.count_ones()).sum();
        if (bit_sum & 0xFF) != (msg[13] as u32) {
            continue;
        }

        let id = msg[14] as i64;
        let battery_low = (msg[25] & 0x80) != 0;
        let temp_ok = (msg[20] & 0x0F) <= 9;
        let mut temp_raw = ((msg[20] & 0x0F) as i32)
            + (((msg[20] >> 4) as i32) * 10)
            + (((msg[21] & 0x0F) as i32) * 100);
        if (msg[25] & 0x0F) != 0 {
            temp_raw = -temp_raw;
        }
        let temp_c = (temp_raw as f64) * 0.1;
        let hum_ok = (msg[22] & 0x0F) <= 9;
        let humidity = ((msg[22] & 0x0F) + ((msg[22] >> 4) * 10)) as i64;
        let wind_dir = ((msg[17] >> 4) as f64) * 22.5;
        let gust_ms = ((((msg[17] & 0x0F) as i32) << 8) + (msg[16] as i32)) as f64 * 0.1;
        let wind_ms = (((msg[18] & 0x0F) as i32)
            + (((msg[18] >> 4) as i32) * 10)
            + (((msg[19] & 0x0F) as i32) * 100)) as f64
            * 0.1;
        let rain_mm = (((msg[23] & 0x0F) as i32)
            + (((msg[23] >> 4) as i32) * 10)
            + (((msg[24] & 0x0F) as i32) * 100)
            + (((msg[24] >> 4) as i32) * 1000)) as f64
            * 0.1;

        let mut fields = vec![
            IsmField::str("model", "", "Bresser-5in1"),
            IsmField::int("id", "", id),
            IsmField::int("battery_ok", "Battery", i64::from(!battery_low)),
        ];
        if temp_ok {
            fields.push(IsmField::float_fmt(
                "temperature_C",
                "Temperature",
                temp_c,
                format!("{temp_c:.1} C"),
            ));
        }
        if hum_ok {
            fields.push(IsmField::float_fmt(
                "humidity",
                "Humidity",
                humidity as f64,
                format!("{humidity} %"),
            ));
        }
        fields.push(IsmField::float_fmt(
            "wind_max_m_s",
            "Wind Gust",
            gust_ms,
            format!("{gust_ms:.1} m/s"),
        ));
        fields.push(IsmField::float_fmt(
            "wind_avg_m_s",
            "Wind Speed",
            wind_ms,
            format!("{wind_ms:.1} m/s"),
        ));
        fields.push(IsmField::float_fmt(
            "wind_dir_deg",
            "Direction",
            wind_dir,
            format!("{wind_dir:.1} deg"),
        ));
        fields.push(IsmField::float_fmt(
            "rain_mm",
            "Rain",
            rain_mm,
            format!("{rain_mm:.1} mm"),
        ));
        fields.push(IsmField::str("mic", "Integrity", "CHECKSUM"));
        return Some(fields);
    }
    None
}

fn decode_tpms_renault_fsk(bb: &BitBuffer) -> Option<Vec<IsmField>> {
    let mut inv = bb.clone();
    inv.invert();
    let preamble = [0xAA, 0xA9];

    for candidate in [bb, &inv] {
        for r in 0..candidate.num_rows {
            let row_bits = candidate.bits_per_row[r] as usize;
            let mut pos = 0usize;
            while pos + 16 + 144 <= row_bits {
                let found = candidate.search(r, pos, &preamble, 16);
                if found + 16 + 144 > row_bits {
                    break;
                }
                let mut pkt = BitBuffer::new();
                candidate.manchester_decode(r, found + 16, &mut pkt, 160);
                if pkt.bits_per_row[0] >= 72 {
                    let b = &pkt.bb[0][0..9];
                    if crc8(&b[0..8], 0x07, 0x00) == b[8] {
                        let flags = b[0] >> 2;
                        let id = ((b[5] as u32) << 16) | ((b[4] as u32) << 8) | (b[3] as u32);
                        let pressure_raw = (((b[0] & 0x03) as u16) << 8) | (b[1] as u16);
                        let pressure_kpa = (pressure_raw as f64) * 0.75;
                        let temp_c = (b[2] as i32 - 30) as f64;

                        return Some(vec![
                            IsmField::str("model", "", "Renault"),
                            IsmField::str("type", "Type", "TPMS"),
                            IsmField::str("id", "", format!("{id:06x}")),
                            IsmField::str("flags", "Flags", format!("{flags:02x}")),
                            IsmField::float_fmt(
                                "pressure_kPa",
                                "Pressure",
                                pressure_kpa,
                                format!("{pressure_kpa:.1} kPa"),
                            ),
                            IsmField::float_fmt(
                                "temperature_C",
                                "Temperature",
                                temp_c,
                                format!("{temp_c:.0} C"),
                            ),
                            IsmField::str("mic", "Integrity", "CRC"),
                        ]);
                    }
                }
                pos = found + 16;
            }
        }
    }
    None
}

/// Optional `rtl_433 -A` Pulse Analyzer fallback for inspecting unknown OOK/FSK ISM bursts.
fn analyze_unknown_pulses(pulses: &PulseData) -> Option<(&'static str, Vec<IsmField>)> {
    let n = pulses.num_pulses();
    if n < 18 {
        return None;
    }
    let to_us = 1.0e6f32 / (pulses.sample_rate.max(1) as f32);
    let mut sum_p = 0.0f64;
    let mut min_p = f32::MAX;
    let mut max_p = 0.0f32;
    for &pw in pulses.pulse.iter().take(n) {
        let us = (pw as f32) * to_us;
        sum_p += us as f64;
        min_p = min_p.min(us);
        max_p = max_p.max(us);
    }
    let avg_p = sum_p / (n as f64);
    let mod_tag = if pulses.is_fsk { "FSK" } else { "ASK" };
    let guess = if pulses.is_fsk {
        "FSK_PCM"
    } else if (max_p / min_p.max(1.0)) > 2.1 {
        "OOK_PWM"
    } else {
        "OOK_PPM"
    };

    Some((
        mod_tag,
        vec![
            IsmField::str("model", "", "Pulse-Analyzer"),
            IsmField::str("id", "Guess", guess),
            IsmField::int("count", "Pulses", n as i64),
            IsmField::float_fmt(
                "pulse_avg_us",
                "Avg Pulse",
                avg_p,
                format!("{avg_p:.0} us ({min_p:.0}..{max_p:.0} us)"),
            ),
        ],
    ))
}
