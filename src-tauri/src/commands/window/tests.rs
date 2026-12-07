use super::*;

/// 方案 A 机器可查承诺：Pill 与 Bar 均不启用原生 DWM 阴影，
/// 彻底消除 GDI 阶梯区域导致的粗糙毛刺和残影问题。
#[test]
fn shadow_always_disabled() {
    assert!(!CapsuleForm::Pill.wants_shadow());
    assert!(!CapsuleForm::Bar.wants_shadow());
}

#[test]
fn capsule_geometry_logical_bounds() {
    let pill = CapsuleGeometry {
        form: CapsuleForm::Pill,
        edge: ScreenEdge::Top,
    };
    let (px, py, pw, ph) = capsule_content_logical(pill);
    assert!(pw > 0 && ph > 0);
    assert!(px >= 0 && py >= 0);

    let bar = CapsuleGeometry {
        form: CapsuleForm::Bar,
        edge: ScreenEdge::Top,
    };
    let (_, _, bw, bh) = capsule_content_logical(bar);
    assert!(bw > 0 && bh > 0 && bh < ph);
}

#[test]
fn lparam_unpacks_signed_coordinates() {
    // x = -10 (0xFFF6), y = 42 (0x002A)
    let lparam: isize = ((42i32 as u32) << 16 | (0xFFF6u32)) as i32 as isize;
    let pt = lparam_screen_point(lparam);
    assert_eq!(pt.x, -10);
    assert_eq!(pt.y, 42);
}
