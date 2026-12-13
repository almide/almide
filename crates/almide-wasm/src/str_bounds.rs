use crate::emitter::Emitter;
use crate::string_scan::str_byte;
use crate::witness::bounds;

impl Emitter<'_> {
    pub(crate) fn str_test(&mut self) -> Option<bounds::Site> {
        let site = bounds::site(None);
        bounds::check(site, self.f);
        site
    }

    pub(crate) fn str_loop_exit(&mut self) -> Option<bounds::Site> {
        let site = bounds::site(None);
        bounds::exit(site, self.f);
        site
    }

    pub(crate) fn str_read(&mut self, site: Option<bounds::Site>) {
        bounds::access(site, false, self.f);
    }

    pub(crate) fn str_byte_at(&mut self, site: Option<bounds::Site>, s: u32, k: Option<u32>) {
        let mut i = self.f.instructions();
        i.local_get(s);
        if let Some(k) = k {
            i.local_get(k).i32_add();
        }
        i.i32_load8_u(str_byte());
        bounds::access(site, false, self.f);
    }
}
