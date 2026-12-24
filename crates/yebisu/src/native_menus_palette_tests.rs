#![cfg(any())] // PORTING: not adapted to the input port yet
use super::*;

#[gpui::test]
fn menu_settings_palette_share_command_availability_on_both_hosts(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, _wire) = crate::palette::tests::support::connected(cx, core);
        for prefix in [false, true] {
            for priority in [false, true] {
                for control in [false, true] {
                    view.update(cx, |this, _| {
                        this.actions.herdr_prefix = prefix;
                        this.actions.terminal_priority = priority;
                        this.terminal.input.options.command_control = control;
                        let palette = this.palette_catalog();
                        let forced = this.chrome_state().sidebar_forced;
                        let settings = crate::settings_pages::keyboard::shortcut_rows_in_context(
                            &this.terminal, &this.actions, forced,
                        );
                        let mut menus = NativeMenus::default();
                        menus.refresh_in_context(&this.terminal, &this.actions, true, forced);
                        for row in &palette {
                            let Some(page) = settings.iter().find(|page| page.command_id == Some(row.info.name)) else {
                                panic!("Settings missing {}", row.info.name)
                            };
                            let case = format!("{} core={core} prefix={prefix} priority={priority} control={control}", row.info.name);
                            assert_eq!(page.available, row.available, "Settings {case}");
                            assert_eq!(page.reason, row.reason, "reason {case}");
                            assert_eq!(row.available, row.reason.is_none(), "reason consistency {case}");
                            if in_os_menu(row) {
                                let Some((_, _, enabled)) = menus.rows.iter().find(|(name, _, _)| name == row.info.name) else {
                                    panic!("menu missing {case}")
                                };
                                assert_eq!(*enabled, row.available, "menu {case}");
                            }
                        }
                    });
                }
            }
        }
    }
}
