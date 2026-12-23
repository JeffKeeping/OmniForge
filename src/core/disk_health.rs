use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartAttribute {
    pub id: String,
    pub name: String,
    pub current: Option<u8>,
    pub worst: Option<u8>,
    pub threshold: Option<u8>,
    pub raw_value: String,
    pub display_value: String,
    pub status: String, // "good" | "caution" | "bad"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicalDiskHealth {
    pub disk_index: u32,
    pub model: String,
    pub firmware: String,
    pub serial: String,
    pub interface_type: String,
    pub media_type: String, // "NVMe SSD" | "SATA SSD" | "HDD" | "USB"
    pub capacity_bytes: u64,
    pub drive_letters: Vec<String>,
    pub health_status: String, // "good" | "caution" | "bad" | "unknown"
    pub health_percent: Option<u8>,
    pub temperature_c: Option<i32>,
    pub power_on_hours: Option<u64>,
    pub power_cycles: Option<u64>,
    pub host_reads_gb: Option<f64>,
    pub host_writes_gb: Option<f64>,
    pub unsafe_shutdowns: Option<u64>,
    pub media_errors: Option<u64>,
    pub available_spare: Option<u8>,
    pub temp_sensors_c: Vec<i32>,
    pub avg_daily_write_gb: Option<f64>,
    pub smart_available: bool,
    pub requires_admin_for_smart: bool,
    pub attributes: Vec<SmartAttribute>,
}

#[cfg(windows)]
fn map_drive_letters_to_disk_numbers() -> HashMap<u32, Vec<String>> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Ioctl::VOLUME_DISK_EXTENTS;
    use windows::Win32::System::IO::DeviceIoControl;
    const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x00560000;

    let mut map: HashMap<u32, Vec<String>> = HashMap::new();
    for d in crate::core::system::list_drives() {
        let vol = format!(r"\\.\{}:", d.letter);
        let wide: Vec<u16> = OsStr::new(&vol).encode_wide().chain(Some(0)).collect();
        unsafe {
            let Ok(h) = CreateFileW(
                PCWSTR(wide.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                Default::default(),
                None,
            ) else {
                continue;
            };
            let mut buf = [0u64; 64];
            let mut ret = 0u32;
            if DeviceIoControl(
                h,
                IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
                None,
                0,
                Some(buf.as_mut_ptr().cast()),
                (buf.len() * std::mem::size_of::<u64>()) as u32,
                Some(&mut ret),
                None,
            )
            .is_ok()
            {
                let vde = std::ptr::read_unaligned(buf.as_ptr() as *const VOLUME_DISK_EXTENTS);
                if vde.NumberOfDiskExtents >= 1 {
                    let disk_num = vde.Extents[0].DiskNumber;
                    map.entry(disk_num).or_default().push(format!("{}:", d.letter));
                }
            }
            let _ = CloseHandle(h);
        }
    }
    map
}

#[cfg(windows)]
fn extract_cstr(buf: &[u8], offset: u32) -> String {
    let off = offset as usize;
    if off == 0 || off >= buf.len() {
        return String::new();
    }
    let slice = &buf[off..];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).trim().to_string()
}

#[cfg(windows)]
fn read_u128_le(slice: &[u8]) -> u128 {
    let mut arr = [0u8; 16];
    arr.copy_from_slice(&slice[..16]);
    u128::from_le_bytes(arr)
}

#[cfg(windows)]
#[repr(C)]
struct StorageProtocolQuery {
    property_id: u32,
    query_type: u32,
    protocol_type: u32,
    data_type: u32,
    protocol_data_request_value: u32,
    protocol_data_request_subvalue: u32,
    protocol_data_offset: u32,
    protocol_data_length: u32,
    fixed_protocol_return_data: u32,
    protocol_data_request_subvalue2: u32,
    protocol_data_request_subvalue3: u32,
    protocol_data_request_subvalue4: u32,
}

#[cfg(windows)]
fn query_nvme_health_log(handle: windows::Win32::Foundation::HANDLE) -> Option<[u8; 512]> {
    use windows::Win32::System::Ioctl::IOCTL_STORAGE_QUERY_PROPERTY;
    use windows::Win32::System::IO::DeviceIoControl;

    // StorageAdapterProtocolSpecificProperty = 49, StorageDeviceProtocolSpecificProperty = 50
    // PropertyStandardQuery = 0, ProtocolTypeNvme = 3, NVMeDataTypeLogPage = 2, LogPageHealthInfo = 2
    for prop_id in [49u32, 50u32] {
        let header_size = std::mem::size_of::<StorageProtocolQuery>();
        let mut buf = vec![0u8; header_size + 512];
        let query = StorageProtocolQuery {
            property_id: prop_id,
            query_type: 0,
            protocol_type: 3,
            data_type: 2,
            protocol_data_request_value: 0x02, // NVME_LOG_PAGE_HEALTH_INFO
            protocol_data_request_subvalue: 0,
            protocol_data_offset: 40, // sizeof(STORAGE_PROTOCOL_SPECIFIC_DATA)
            protocol_data_length: 512,
            fixed_protocol_return_data: 0,
            protocol_data_request_subvalue2: 0,
            protocol_data_request_subvalue3: 0,
            protocol_data_request_subvalue4: 0,
        };

        unsafe {
            std::ptr::copy_nonoverlapping(
                (&query as *const StorageProtocolQuery).cast::<u8>(),
                buf.as_mut_ptr(),
                header_size,
            );
            let mut ret = 0u32;
            let ok = DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                Some(buf.as_ptr().cast()),
                buf.len() as u32,
                Some(buf.as_mut_ptr().cast()),
                buf.len() as u32,
                Some(&mut ret),
                None,
            )
            .is_ok();

            if ok && (ret as usize) >= header_size + 192 {
                // Output is STORAGE_PROTOCOL_DATA_DESCRIPTOR:
                // Version(4) + Size(4) + STORAGE_PROTOCOL_SPECIFIC_DATA(40) = 48 bytes before payload
                let data_off = u32::from_le_bytes(buf[24..28].try_into().ok()?) as usize;
                let payload_start = 8 + data_off;
                if payload_start + 512 <= buf.len() {
                    let mut out = [0u8; 512];
                    out.copy_from_slice(&buf[payload_start..payload_start + 512]);
                    // Sanity check: composite temp in Kelvin should be plausible (200K..450K)
                    let kelvin = u16::from_le_bytes([out[1], out[2]]);
                    if (200..=450).contains(&kelvin) {
                        return Some(out);
                    }
                }
            }
        }
    }
    None
}

#[cfg(windows)]
fn parse_nvme_health(log: &[u8; 512], disk: &mut PhysicalDiskHealth) {
    let critical_warning = log[0];
    let temp_kelvin = u16::from_le_bytes([log[1], log[2]]) as i32;
    let temp_c = temp_kelvin - 273;
    let avail_spare = log[3];
    let spare_thresh = log[4];
    let pct_used = log[5];

    let data_units_read = read_u128_le(&log[32..48]);
    let data_units_written = read_u128_le(&log[48..64]);
    let host_read_cmds = read_u128_le(&log[64..80]);
    let host_write_cmds = read_u128_le(&log[80..96]);
    let controller_busy_min = read_u128_le(&log[96..112]);
    let power_cycles = read_u128_le(&log[112..128]) as u64;
    let power_on_hours = read_u128_le(&log[128..144]) as u64;
    let unsafe_shutdowns = read_u128_le(&log[144..160]) as u64;
    let media_errors = read_u128_le(&log[160..176]) as u64;
    let error_log_entries = read_u128_le(&log[176..192]) as u64;

    // 1 Data Unit = 1000 * 512 bytes = 512,000 bytes
    let reads_gb = (data_units_read as f64 * 512_000.0) / (1024.0 * 1024.0 * 1024.0);
    let writes_gb = (data_units_written as f64 * 512_000.0) / (1024.0 * 1024.0 * 1024.0);
    let health_pct = 100u8.saturating_sub(pct_used);

    disk.smart_available = true;
    disk.temperature_c = Some(temp_c);
    disk.available_spare = Some(avail_spare);
    disk.health_percent = Some(health_pct);
    disk.power_on_hours = Some(power_on_hours);
    disk.power_cycles = Some(power_cycles);
    disk.host_reads_gb = Some((reads_gb * 10.0).round() / 10.0);
    disk.host_writes_gb = Some((writes_gb * 10.0).round() / 10.0);
    disk.unsafe_shutdowns = Some(unsafe_shutdowns);
    disk.media_errors = Some(media_errors);

    // Extra NVMe Temperature Sensors 1..4 (bytes 200..208, little-endian Kelvin)
    let mut extra_temps = Vec::new();
    for s in 0..4usize {
        let off = 200 + s * 2;
        if off + 2 <= log.len() {
            let k = u16::from_le_bytes([log[off], log[off + 1]]) as i32;
            if (220..=420).contains(&k) {
                extra_temps.push(k - 273);
            }
        }
    }
    disk.temp_sensors_c = extra_temps;
    if power_on_hours >= 24 && writes_gb > 0.0 {
        let days = power_on_hours as f64 / 24.0;
        disk.avg_daily_write_gb = Some(((writes_gb / days) * 10.0).round() / 10.0);
    }

    disk.health_status = if critical_warning != 0 || media_errors > 0 || health_pct <= 10 || avail_spare < spare_thresh {
        "bad".into()
    } else if health_pct <= 30 || temp_c >= 65 {
        "caution".into()
    } else {
        "good".into()
    };

    let fmt_data = |gb: f64| -> String {
        if gb >= 1024.0 {
            format!("{:.2} TB", gb / 1024.0)
        } else {
            format!("{:.1} GB", gb)
        }
    };

    disk.attributes = vec![
        SmartAttribute {
            id: "01".into(),
            name: "严重警告标志".into(),
            current: None,
            worst: None,
            threshold: None,
            raw_value: format!("0x{:02X}", critical_warning),
            display_value: if critical_warning == 0 { "正常".into() } else { format!("警告 0x{:02X}", critical_warning) },
            status: if critical_warning == 0 { "good" } else { "bad" }.into(),
        },
        SmartAttribute {
            id: "02".into(),
            name: "综合温度".into(),
            current: None,
            worst: None,
            threshold: None,
            raw_value: format!("{} K", temp_kelvin),
            display_value: format!("{} °C", temp_c),
            status: if temp_c >= 70 { "bad" } else if temp_c >= 60 { "caution" } else { "good" }.into(),
        },
        SmartAttribute {
            id: "03".into(),
            name: "可用备用空间".into(),
            current: Some(avail_spare),
            worst: None,
            threshold: Some(spare_thresh),
            raw_value: format!("{}%", avail_spare),
            display_value: format!("{}% (阈值 {}%)", avail_spare, spare_thresh),
            status: if avail_spare < spare_thresh { "bad" } else { "good" }.into(),
        },
        SmartAttribute {
            id: "05".into(),
            name: "已用寿命百分比".into(),
            current: Some(health_pct),
            worst: None,
            threshold: None,
            raw_value: format!("{}%", pct_used),
            display_value: format!("已用 {}% · 剩余 {}%", pct_used, health_pct),
            status: if health_pct <= 10 { "bad" } else if health_pct <= 30 { "caution" } else { "good" }.into(),
        },
        SmartAttribute {
            id: "06".into(),
            name: "累计主机读取量".into(),
            current: None,
            worst: None,
            threshold: None,
            raw_value: format!("0x{:X}", data_units_read),
            display_value: fmt_data(reads_gb),
            status: "good".into(),
        },
        SmartAttribute {
            id: "07".into(),
            name: "累计主机写入量".into(),
            current: None,
            worst: None,
            threshold: None,
            raw_value: format!("0x{:X}", data_units_written),
            display_value: fmt_data(writes_gb),
            status: "good".into(),
        },
        SmartAttribute {
            id: "08".into(),
            name: "主机读取命令数".into(),
            current: None,
            worst: None,
            threshold: None,
            raw_value: format!("0x{:X}", host_read_cmds),
            display_value: format!("{}", host_read_cmds),
            status: "good".into(),
        },
        SmartAttribute {
            id: "09".into(),
            name: "主机写入命令数".into(),
            current: None,
            worst: None,
            threshold: None,
            raw_value: format!("0x{:X}", host_write_cmds),
            display_value: format!("{}", host_write_cmds),
            status: "good".into(),
        },
        SmartAttribute {
            id: "0A".into(),
            name: "控制器繁忙时间".into(),
            current: None,
            worst: None,
            threshold: None,
            raw_value: format!("{} min", controller_busy_min),
            display_value: format!("{} 分钟", controller_busy_min),
            status: "good".into(),
        },
        SmartAttribute {
            id: "0B".into(),
            name: "通电次数".into(),
            current: None,
            worst: None,
            threshold: None,
            raw_value: format!("0x{:X}", power_cycles),
            display_value: format!("{} 次", power_cycles),
            status: "good".into(),
        },
        SmartAttribute {
            id: "0C".into(),
            name: "通电时间".into(),
            current: None,
            worst: None,
            threshold: None,
            raw_value: format!("0x{:X}", power_on_hours),
            display_value: format!("{} 小时", power_on_hours),
            status: "good".into(),
        },
        SmartAttribute {
            id: "0D".into(),
            name: "不安全关机次数".into(),
            current: None,
            worst: None,
            threshold: None,
            raw_value: format!("0x{:X}", unsafe_shutdowns),
            display_value: format!("{} 次", unsafe_shutdowns),
            status: "good".into(),
        },
        SmartAttribute {
            id: "0E".into(),
            name: "媒体与数据完整性错误".into(),
            current: None,
            worst: None,
            threshold: None,
            raw_value: format!("0x{:X}", media_errors),
            display_value: format!("{}", media_errors),
            status: if media_errors > 0 { "bad" } else { "good" }.into(),
        },
        SmartAttribute {
            id: "0F".into(),
            name: "错误日志条目数".into(),
            current: None,
            worst: None,
            threshold: None,
            raw_value: format!("0x{:X}", error_log_entries),
            display_value: format!("{}", error_log_entries),
            status: "good".into(),
        },
    ];
}

#[cfg(windows)]
fn ata_attr_name(id: u8) -> &'static str {
    match id {
        0x01 => "底层数据读取错误率",
        0x05 => "重映射扇区计数",
        0x07 => "寻道错误率",
        0x09 => "通电时间",
        0x0A => "电机起转重试计数",
        0x0C => "通电次数",
        0xA8 => "SATA PHY 错误计数",
        0xAA => "可用保留块",
        0xAD => "平均擦写次数",
        0xAE => "意外断电计数",
        0xB7 => "SATA 降速计数",
        0xB8 => "端到端错误",
        0xBB => "报告的无法纠正错误",
        0xBC => "命令超时",
        0xBE => "气流温度",
        0xC0 => "断电磁头收回计数",
        0xC1 => "磁头加载/卸载循环",
        0xC2 => "温度",
        0xC4 => "扇区重映射事件计数",
        0xC5 => "当前待映射扇区数",
        0xC6 => "脱机无法纠正扇区数",
        0xC7 => "UltraDMA CRC 错误计数",
        0xE7 => "SSD 剩余寿命",
        0xE9 => "媒体磨损指示器",
        0xF1 => "累计主机写入量",
        0xF2 => "累计主机读取量",
        _ => "厂商自定义属性",
    }
}

#[cfg(windows)]
fn query_sata_smart(handle: windows::Win32::Foundation::HANDLE, disk: &mut PhysicalDiskHealth) -> bool {
    use windows::Win32::System::Ioctl::{IOCTL_STORAGE_PREDICT_FAILURE, STORAGE_PREDICT_FAILURE};
    use windows::Win32::System::IO::DeviceIoControl;

    let mut spf = STORAGE_PREDICT_FAILURE::default();
    let mut ret = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_PREDICT_FAILURE,
            None,
            0,
            Some((&mut spf as *mut STORAGE_PREDICT_FAILURE).cast()),
            std::mem::size_of::<STORAGE_PREDICT_FAILURE>() as u32,
            Some(&mut ret),
            None,
        )
        .is_ok()
    };
    if !ok {
        return false;
    }

    let vendor = &spf.VendorSpecific;
    let mut attrs = Vec::new();
    let mut has_caution = false;
    let has_bad = spf.PredictFailure != 0;

    // Standard ATA SMART attribute table: starts at byte 2, up to 30 entries x 12 bytes
    for i in 0..30 {
        let base = 2 + i * 12;
        if base + 12 > vendor.len() {
            break;
        }
        let id = vendor[base];
        if id == 0 {
            continue;
        }
        let current = vendor[base + 3];
        let worst = vendor[base + 4];
        let raw_bytes = &vendor[base + 5..base + 11];
        let mut raw_u64 = 0u64;
        for (idx, &b) in raw_bytes.iter().enumerate() {
            raw_u64 |= (b as u64) << (idx * 8);
        }

        let mut status = "good";
        let display = match id {
            0x09 => {
                let hrs = raw_u64 & 0xFFFF_FFFF;
                disk.power_on_hours = Some(hrs);
                format!("{} 小时", hrs)
            }
            0x0C => {
                let cnt = raw_u64 & 0xFFFF_FFFF;
                disk.power_cycles = Some(cnt);
                format!("{} 次", cnt)
            }
            0xC2 | 0xBE => {
                let temp = (raw_u64 & 0xFF) as i32;
                if (1..=100).contains(&temp) {
                    disk.temperature_c = Some(temp);
                    if temp >= 65 {
                        status = "caution";
                        has_caution = true;
                    }
                    format!("{} °C", temp)
                } else {
                    format!("{}", raw_u64)
                }
            }
            0x05 | 0xC5 | 0xC6 => {
                if raw_u64 > 0 {
                    status = "caution";
                    has_caution = true;
                }
                format!("{}", raw_u64)
            }
            0xE7 | 0xE9 => {
                disk.health_percent = Some(current.min(100));
                format!("{}%", current.min(100))
            }
            _ => format!("{}", raw_u64),
        };

        attrs.push(SmartAttribute {
            id: format!("{:02X}", id),
            name: ata_attr_name(id).into(),
            current: Some(current),
            worst: Some(worst),
            threshold: None,
            raw_value: format!("0x{:012X}", raw_u64),
            display_value: display,
            status: status.into(),
        });
    }

    if attrs.is_empty() {
        return false;
    }
    disk.smart_available = true;
    disk.attributes = attrs;
    if disk.health_percent.is_none() {
        disk.health_percent = Some(if has_bad { 20 } else if has_caution { 75 } else { 100 });
    }
    disk.health_status = if has_bad {
        "bad"
    } else if has_caution {
        "caution"
    } else {
        "good"
    }
    .into();
    true
}

#[cfg(windows)]
pub fn scan_physical_disks() -> Vec<PhysicalDiskHealth> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Ioctl::{
        PropertyStandardQuery, StorageDeviceProperty, GET_LENGTH_INFORMATION,
        IOCTL_DISK_GET_LENGTH_INFO, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR,
        STORAGE_PROPERTY_QUERY,
    };
    use windows::Win32::System::IO::DeviceIoControl;

    let letter_map = map_drive_letters_to_disk_numbers();
    let admin = crate::core::system::is_elevated();
    let mut disks = Vec::new();

    for idx in 0..16u32 {
        let path = format!(r"\\.\PhysicalDrive{}", idx);
        let wide: Vec<u16> = OsStr::new(&path).encode_wide().chain(Some(0)).collect();

        // Try RW first (needed for full SMART/NVMe), fallback to metadata-only (access = 0)
        let (handle, has_rw) = unsafe {
            if let Ok(h) = CreateFileW(
                PCWSTR(wide.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                Default::default(),
                None,
            ) {
                (h, true)
            } else if let Ok(h) = CreateFileW(
                PCWSTR(wide.as_ptr()),
                GENERIC_READ.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                Default::default(),
                None,
            ) {
                (h, true)
            } else if let Ok(h) = CreateFileW(
                PCWSTR(wide.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                Default::default(),
                None,
            ) {
                (h, false)
            } else {
                continue;
            }
        };

        // 1. StorageDeviceProperty (Model, Firmware, Serial, BusType)
        let mut model = format!("PhysicalDrive {}", idx);
        let mut firmware = "-".to_string();
        let mut serial = "-".to_string();
        let mut bus_code = 0u32;

        unsafe {
            let query = STORAGE_PROPERTY_QUERY {
                PropertyId: StorageDeviceProperty,
                QueryType: PropertyStandardQuery,
                AdditionalParameters: [0],
            };
            let mut out = vec![0u8; 2048];
            let mut ret = 0u32;
            if DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                Some((&query as *const STORAGE_PROPERTY_QUERY).cast()),
                std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32,
                Some(out.as_mut_ptr().cast()),
                out.len() as u32,
                Some(&mut ret),
                None,
            )
            .is_ok()
                && (ret as usize) >= std::mem::size_of::<STORAGE_DEVICE_DESCRIPTOR>()
            {
                let desc = std::ptr::read_unaligned(out.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR);
                let vendor = extract_cstr(&out, desc.VendorIdOffset);
                let prod = extract_cstr(&out, desc.ProductIdOffset);
                let combined = format!("{} {}", vendor, prod).trim().to_string();
                if !combined.is_empty() {
                    model = combined;
                }
                let rev = extract_cstr(&out, desc.ProductRevisionOffset);
                if !rev.is_empty() {
                    firmware = rev;
                }
                let ser = extract_cstr(&out, desc.SerialNumberOffset);
                if !ser.is_empty() {
                    serial = ser;
                }
                bus_code = desc.BusType.0 as u32;
            }
        }

        let (interface_type, media_type) = match bus_code {
            17 => ("NVMe", "NVMe SSD"),
            11 => ("SATA", "SATA"),
            7 => ("USB", "USB 存储"),
            8 => ("RAID", "RAID"),
            10 => ("SAS", "SAS"),
            1 => ("SCSI", "SCSI"),
            _ => ("Storage", "本地磁盘"),
        };

        // 2. Exact capacity via IOCTL_DISK_GET_LENGTH_INFO
        let mut capacity_bytes = 0u64;
        unsafe {
            let mut len_info = GET_LENGTH_INFORMATION::default();
            let mut ret = 0u32;
            if DeviceIoControl(
                handle,
                IOCTL_DISK_GET_LENGTH_INFO,
                None,
                0,
                Some((&mut len_info as *mut GET_LENGTH_INFORMATION).cast()),
                std::mem::size_of::<GET_LENGTH_INFORMATION>() as u32,
                Some(&mut ret),
                None,
            )
            .is_ok()
            {
                capacity_bytes = len_info.Length as u64;
            }
        }

        let mut disk = PhysicalDiskHealth {
            disk_index: idx,
            model,
            firmware,
            serial,
            interface_type: interface_type.into(),
            media_type: media_type.into(),
            capacity_bytes,
            drive_letters: letter_map.get(&idx).cloned().unwrap_or_default(),
            health_status: "unknown".into(),
            health_percent: None,
            temperature_c: None,
            power_on_hours: None,
            power_cycles: None,
            host_reads_gb: None,
            host_writes_gb: None,
            unsafe_shutdowns: None,
            media_errors: None,
            available_spare: None,
            temp_sensors_c: Vec::new(),
            avg_daily_write_gb: None,
            smart_available: false,
            requires_admin_for_smart: !admin && !has_rw,
            attributes: Vec::new(),
        };

        // 3. Query NVMe Health Log first, then fallback to SATA SMART
        if let Some(nvme_log) = query_nvme_health_log(handle) {
            parse_nvme_health(&nvme_log, &mut disk);
        } else if has_rw {
            query_sata_smart(handle, &mut disk);
        }

        unsafe {
            let _ = CloseHandle(handle);
        }

        // Fill capacity from mapped volumes if IOCTL_DISK_GET_LENGTH_INFO needed admin
        if disk.capacity_bytes == 0 && !disk.drive_letters.is_empty() {
            let sum: u64 = crate::core::system::list_drives()
                .iter()
                .filter(|d| disk.drive_letters.contains(&format!("{}:", d.letter)))
                .map(|d| d.total_bytes)
                .sum();
            disk.capacity_bytes = sum;
        }

        disks.push(disk);
    }

    disks
}

#[cfg(not(windows))]
pub fn scan_physical_disks() -> Vec<PhysicalDiskHealth> {
    Vec::new()
}
