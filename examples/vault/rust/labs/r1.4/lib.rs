pub struct Package {
    pub name: String,
    pub version: String,
}

impl Package {
    pub fn label(&self) -> String {
        let _ = (&self.name, &self.version);
        String::new()
    }
}

pub fn rename(pkg: Package, _name: String) -> Package {
    pkg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_borrows_without_moving() {
        let pkg = Package {
            name: String::from("opsi"),
            version: String::from("0.1.0"),
        };
        assert_eq!(pkg.label(), "opsi 0.1.0");
        assert_eq!(pkg.name, "opsi");
    }

    #[test]
    fn rename_updates_name_and_keeps_version() {
        let pkg = Package {
            name: String::from("opsi"),
            version: String::from("0.1.0"),
        };
        let updated = rename(pkg, String::from("opsimath"));
        assert_eq!(updated.name, "opsimath");
        assert_eq!(updated.version, "0.1.0");
    }
}
