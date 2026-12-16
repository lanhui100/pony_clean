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

#[test]
fn decide_clickthrough_enters_interactive_on_exact_hit() {
    let rect = PhysicalRect {
        x: 118,
        y: 8,
        w: 184,
        h: 34,
    };

    // 穿透态下进入精确命中区 -> 切换为交互态（false）
    assert!(!decide_clickthrough(
        POINT { x: 118, y: 8 },
        rect,
        true,
        false,
        false,
        6,
    ));
    assert!(!decide_clickthrough(
        POINT { x: 210, y: 25 },
        rect,
        true,
        false,
        false,
        6,
    ));
    assert!(!decide_clickthrough(
        POINT { x: 301, y: 41 },
        rect,
        true,
        false,
        false,
        6,
    ));

    // 穿透态下即使位于外扩 6px 滞回带内，只要未进入精确 rect 仍保持穿透（true）
    assert!(decide_clickthrough(
        POINT { x: 117, y: 20 },
        rect,
        true,
        false,
        false,
        6,
    ));
    assert!(decide_clickthrough(
        POINT { x: 302, y: 20 },
        rect,
        true,
        false,
        false,
        6,
    ));
    assert!(decide_clickthrough(
        POINT { x: 210, y: 7 },
        rect,
        true,
        false,
        false,
        6,
    ));
    assert!(decide_clickthrough(
        POINT { x: 210, y: 42 },
        rect,
        true,
        false,
        false,
        6,
    ));
}

#[test]
fn decide_clickthrough_hysteresis_prevents_early_passthrough() {
    let rect = PhysicalRect {
        x: 118,
        y: 8,
        w: 184,
        h: 34,
    };
    // 外扩 6px 后为 x: [112, 308), y: [2, 48)
    // 交互态下光标滑出精确 rect 但仍在 6px 滞回带内 -> 保持交互态（false），确保前端收到 mouseleave
    assert!(!decide_clickthrough(
        POINT { x: 117, y: 20 },
        rect,
        false,
        false,
        false,
        6,
    ));
    assert!(!decide_clickthrough(
        POINT { x: 112, y: 2 },
        rect,
        false,
        false,
        false,
        6,
    ));
    assert!(!decide_clickthrough(
        POINT { x: 307, y: 47 },
        rect,
        false,
        false,
        false,
        6,
    ));
    assert!(!decide_clickthrough(
        POINT { x: 302, y: 42 },
        rect,
        false,
        false,
        false,
        6,
    ));

    // 移出外扩 6px 边界后切回穿透态（true）
    assert!(decide_clickthrough(
        POINT { x: 111, y: 20 },
        rect,
        false,
        false,
        false,
        6,
    ));
    assert!(decide_clickthrough(
        POINT { x: 308, y: 20 },
        rect,
        false,
        false,
        false,
        6,
    ));
    assert!(decide_clickthrough(
        POINT { x: 210, y: 1 },
        rect,
        false,
        false,
        false,
        6,
    ));
    assert!(decide_clickthrough(
        POINT { x: 210, y: 48 },
        rect,
        false,
        false,
        false,
        6,
    ));
}

#[test]
fn decide_clickthrough_locks_interactive_while_dragging() {
    let rect = PhysicalRect {
        x: 118,
        y: 8,
        w: 184,
        h: 34,
    };

    // dragging == true 时无论光标在何处、之前是否穿透，均强制保持交互态（false）
    assert!(!decide_clickthrough(
        POINT { x: -500, y: -500 },
        rect,
        false,
        true,
        false,
        6,
    ));
    assert!(!decide_clickthrough(
        POINT { x: 999, y: 999 },
        rect,
        true,
        true,
        false,
        6,
    ));
}

#[test]
fn decide_clickthrough_holds_interactive_while_lbutton_down_from_interactive() {
    let rect = PhysicalRect {
        x: 118,
        y: 8,
        w: 184,
        h: 34,
    };

    // 交互态 + 左键按住 -> 即使光标甩出窗口，仍强制保持交互态（防脱手）
    assert!(!decide_clickthrough(
        POINT { x: -200, y: 300 },
        rect,
        false,
        false,
        true,
        6,
    ));

    // 穿透态 + 左键按住（用户正在拖动下层其他应用窗口）+ 光标在命中区外 -> 保持穿透（不抢占下层应用）
    assert!(decide_clickthrough(
        POINT { x: 10, y: 10 },
        rect,
        true,
        false,
        true,
        6,
    ));

    // 穿透态 + 左键按住 + 光标拖过胶囊命中区内 -> 仍保持穿透（绝不抢占下层拖动）
    assert!(decide_clickthrough(
        POINT { x: 210, y: 25 },
        rect,
        true,
        false,
        true,
        6,
    ));
}

#[test]
fn decide_clickthrough_handles_edge_and_degenerate_bounds() {
    let rect = PhysicalRect {
        x: 118,
        y: 8,
        w: 184,
        h: 34,
    };

    // exit_margin_px == 0 或负数时，交互态移出精确边界立即切回穿透
    assert!(decide_clickthrough(
        POINT { x: 117, y: 20 },
        rect,
        false,
        false,
        false,
        0,
    ));
    assert!(decide_clickthrough(
        POINT { x: 302, y: 20 },
        rect,
        false,
        false,
        false,
        -5,
    ));

    // 空矩形在非拖动/非左键按住时始终穿透（即使 exit_margin_px > 0）
    let empty = PhysicalRect {
        x: 100,
        y: 10,
        w: 0,
        h: 34,
    };
    assert!(decide_clickthrough(
        POINT { x: 100, y: 10 },
        empty,
        false,
        false,
        false,
        6,
    ));
    assert!(decide_clickthrough(
        POINT { x: 100, y: 10 },
        empty,
        true,
        false,
        false,
        6,
    ));

    // 极值坐标不发生整数溢出
    let near_min = PhysicalRect {
        x: i32::MIN + 2,
        y: i32::MIN + 2,
        w: 10,
        h: 10,
    };
    assert!(!decide_clickthrough(
        POINT {
            x: i32::MIN,
            y: i32::MIN,
        },
        near_min,
        false,
        false,
        false,
        6,
    ));
}

#[test]
fn logical_rect_scales_for_side_canvas_across_dpi() {
    // 侧边画布 360×140：左边 compact 命中矩形 (8, 18, 44, 104)
    let left_compact = LogicalRect {
        x: 8.0,
        y: 18.0,
        w: 44.0,
        h: 104.0,
    };

    // 100% DPI: 360×140
    let r100 = logical_rect_to_phys_with_canvas(left_compact, 360.0, 140.0, 360, 140).unwrap();
    assert_eq!(
        r100,
        PhysicalRect {
            x: 8,
            y: 18,
            w: 44,
            h: 104,
        }
    );

    // 150% DPI: 540×210
    let r150 = logical_rect_to_phys_with_canvas(left_compact, 360.0, 140.0, 540, 210).unwrap();
    assert_eq!(
        r150,
        PhysicalRect {
            x: 12,
            y: 27,
            w: 66,
            h: 156,
        }
    );

    // 右边 hover-actions 命中矩形 (164, 18, 188, 104) @ 200% DPI: 720×280
    let right_hover = LogicalRect {
        x: 164.0,
        y: 18.0,
        w: 188.0,
        h: 104.0,
    };
    let r200 = logical_rect_to_phys_with_canvas(right_hover, 360.0, 140.0, 720, 280).unwrap();
    assert_eq!(
        r200,
        PhysicalRect {
            x: 328,
            y: 36,
            w: 376,
            h: 208,
        }
    );

    // 非法画布尺寸返回 None
    assert!(logical_rect_to_phys_with_canvas(left_compact, 0.0, 140.0, 360, 140).is_none());
    assert!(logical_rect_to_phys_with_canvas(left_compact, f64::NAN, 140.0, 360, 140).is_none());
}
