#[path = "../../../tests/support/novel.rs"]
mod novel;

use almide_ir::fusion::stdlib_module_is_pure;
use almide_lang::stdlib_info::{bundled_module_declares_effect, BUNDLED_MODULES};

#[test]
fn novel_fusion_purity_is_the_declared_effect_set() {
    let mut effectful = 0;
    for &m in BUNDLED_MODULES {
        let declared = bundled_module_declares_effect(m);
        if declared != Some(false) {
            effectful += 1;
            assert!(!stdlib_module_is_pure(m), "`{m}` declares an effect (or has no readable source) yet fuses as pure");
        }
    }
    assert!(effectful > 0, "the enumeration saw no effect-declaring module: it did not run");
    assert!(!stdlib_module_is_pure("io"));
    assert!(!stdlib_module_is_pure(&novel::module()));
    assert!(stdlib_module_is_pure("list"), "control: `list` declares no effect and must stay fusable");
}
