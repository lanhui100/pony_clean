use super::*;

#[test]
fn logical_rect_scales_across_dpi_levels() {
    // 100% DPI: 420×72
    let r100 = logical_rect_to_phys(DEFAULT_CAPSULE_HIT_RECT, 420, 72).unwrap();
    assert_eq!(
        r100,
        PhysicalRect {
            x: 118,
            y: 8,
            w: 184,
            h: 34,
        }
    );

    // 150% DPI: 630×108
    let r150 = logical_rect_to_phys(DEFAULT_CAPSULE_HIT_RECT, 630, 108).unwrap();
    assert_eq!(
        r150,
        PhysicalRect {
            x: 177,
            y: 12,
            w: 276,
            h: 51,
        }
    );

    // 200% DPI: 840×144
    let r200 = logical_rect_to_phys(DEFAULT_CAPSULE_HIT_RECT, 840, 144).unwrap();
    assert_eq!(
        r200,
        PhysicalRect {
            x: 236,
            y: 16,
            w: 368,
            h: 68,
        }
    );
}

#[test]
fn logical_rect_clamps_to_client_bounds() {
    let oversized = LogicalRect {
        x: -20.0,
        y: -10.0,
        w: 600.0,
        h: 120.0,
    };
    let phys = logical_rect_to_phys(oversized, 420, 72).unwrap();
    assert_eq!(
        phys,
        PhysicalRect {
            x: 0,
            y: 0,
            w: 420,
            h: 72,
        }
    );
    assert!(logical_rect_to_phys(DEFAULT_CAPSULE_HIT_RECT, 0, 72).is_none());
}

#[test]
fn hit_test_point_matches_interior_and_passes_through_transparent_margin() {
    let rect = PhysicalRect {
        x: 118,
        y: 8,
        w: 184,
        h: 34,
    };
    // 命中内容矩形内部与左上边界
    assert!(hit_test_point(POINT { x: 118, y: 8 }, rect));
    assert!(hit_test_point(POINT { x: 210, y: 25 }, rect));
    assert!(hit_test_point(POINT { x: 301, y: 41 }, rect));

    // 右下开区间边界及透明阴影边距返回 false（穿透为 HTTRANSPARENT）
    assert!(!hit_test_point(POINT { x: 117, y: 20 }, rect));
    assert!(!hit_test_point(POINT { x: 302, y: 20 }, rect));
    assert!(!hit_test_point(POINT { x: 210, y: 7 }, rect));
    assert!(!hit_test_point(POINT { x: 210, y: 42 }, rect));
}

#[test]
fn dwm_windows_tier_and_backdrop_parsing() {
    assert_eq!(
        WindowsTier::from_build_number(26100),
        WindowsTier::Win11_22H2Plus
    );
    assert_eq!(
        WindowsTier::from_build_number(22621),
        WindowsTier::Win11_22H2Plus
    );
    assert_eq!(
        WindowsTier::from_build_number(22000),
        WindowsTier::Win11_21H2
    );
    assert_eq!(
        WindowsTier::from_build_number(19045),
        WindowsTier::Win10Fallback
    );

    assert_eq!(
        BackdropMode::parse("acrylic").unwrap().dwm_backdrop_value(),
        3
    );
    assert_eq!(
        BackdropMode::parse("mica_alt")
            .unwrap()
            .dwm_backdrop_value(),
        4
    );
    assert_eq!(BackdropMode::parse("none").unwrap().dwm_backdrop_value(), 1);
    assert!(BackdropMode::parse("invalid").is_err());
}

#[test]
fn lparam_unpacks_signed_coordinates() {
    // x = -10 (0xFFF6), y = 42 (0x002A)
    let lparam: isize = ((42i32 as u32) << 16 | (0xFFF6u32)) as i32 as isize;
    let pt = lparam_screen_point(lparam);
    assert_eq!(pt.x, -10);
    assert_eq!(pt.y, 42);
}
