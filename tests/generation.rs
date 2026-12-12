use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use tauri_rs_ts_ipc::inner_build;

/// A throwaway project with the given files under `src-tauri/src`
struct Project {
    root: PathBuf,
}

impl Project {
    fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "tauri-rs-ts-ipc-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        for (path, content) in files {
            let path = root.join("src-tauri/src").join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        Project { root }
    }

    fn out(&self, name: &str) -> PathBuf {
        self.root.join("out").join(name)
    }

    fn build(&self) {
        inner_build(
            &self.root,
            &self.root.join("out"),
            &self.root.join("src-tauri/src"),
            &self.out("models.ts"),
            &self.out("client.ts"),
            &self.out("listener.ts"),
        );
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.out(name)).unwrap()
    }

    /// The panic message of a build expected to fail
    fn build_error(&self) -> String {
        let err = catch_unwind(AssertUnwindSafe(|| self.build())).expect_err("the build must fail");
        err.downcast_ref::<String>()
            .cloned()
            .or_else(|| err.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn sets_are_arrays_and_nested_options_a_single_null() {
    let project = Project::new(&[(
        "lib.rs",
        "
        pub struct Dto { pub ids: HashSet<u16>, pub sorted: BTreeSet<String>, pub maybe: Option<Option<u8>> }
        #[tauri::command]
        pub fn get() -> Dto { todo!() }
        ",
    )]);
    project.build();

    let models = project.read("models.ts");
    assert!(models.contains("  ids: number[];"), "{models}");
    assert!(models.contains("  sorted: string[];"), "{models}");
    assert!(models.contains("  maybe: number | null;"), "{models}");
}

#[test]
fn locations_have_no_line_numbers() {
    let project = Project::new(&[(
        "logic/commands.rs",
        "
        pub struct Dto { pub id: u16 }
        #[tauri::command]
        pub fn get() -> Dto { todo!() }
        ",
    )]);
    project.build();

    assert!(
        project
            .read("models.ts")
            .contains("// From src-tauri/src/logic/commands.rs\n")
    );
    assert!(
        project
            .read("client.ts")
            .contains("// From src-tauri/src/logic/commands.rs\n")
    );
}

#[test]
fn emit_to_takes_the_payload_from_its_third_argument() {
    let project = Project::new(&[(
        "lib.rs",
        r#"
        pub struct Dto { pub id: u16 }
        fn notify(app: &AppHandle) {
            let payload: Dto = todo!();
            app.emit_to("main", "updated", payload);
        }
        "#,
    )]);
    project.build();

    let listener = project.read("listener.ts");
    assert!(
        listener.contains("onUpdated(callback: (payload: Dto) => void)"),
        "{listener}"
    );
    assert!(project.read("models.ts").contains("export interface Dto"));
}

#[test]
fn the_variables_of_a_function_dont_leak_into_another() {
    let project = Project::new(&[(
        "lib.rs",
        r#"
        pub struct Dto { pub id: u16 }
        fn first(app: AppHandle) {
            let payload: Dto = todo!();
            app.emit("first", payload);
        }
        fn second(app: AppHandle) {
            let payload = 3;
            app.emit("second", payload);
        }
        "#,
    )]);

    let err = project.build_error();
    assert!(err.contains("lib.rs:9"), "{err}");
    assert!(err.contains("`let payload: T = ...;`"), "{err}");
}

#[test]
fn app_handles_are_found_by_their_exact_type_and_through_clones() {
    let project = Project::new(&[(
        "lib.rs",
        r#"
        fn ignored(settings: &AppSettings) {
            settings.emit("ignored", ());
        }
        fn cloned(handle: &AppHandle<R>) {
            let app = handle.clone();
            app.emit("cloned", ());
        }
        "#,
    )]);
    project.build();

    let listener = project.read("listener.ts");
    assert!(listener.contains("onCloned("), "{listener}");
    assert!(!listener.contains("onIgnored("), "{listener}");
}

#[test]
fn imports_resolve_by_their_whole_name_aliases_and_relative_paths() {
    let project = Project::new(&[
        (
            "dto/mod.rs",
            "pub struct Activity { pub id: u16 }\npub struct StrengthActivity { pub sets: u16 }",
        ),
        (
            "dto/other.rs",
            "pub struct Activity { pub other: u16 }\npub struct Renamed { pub id: u16 }",
        ),
        (
            "logic/commands.rs",
            "
            use crate::dto::{StrengthActivity, Activity};
            use crate::dto::other::Renamed as Alias;
            use super::dto::other;
            #[tauri::command]
            pub fn get(alias: Alias) -> Activity { todo!() }
            #[tauri::command]
            pub fn strength() -> StrengthActivity { todo!() }
            ",
        ),
    ]);
    project.build();

    let models = project.read("models.ts");
    assert!(
        models.contains("export interface Activity {\n  id: number;\n}"),
        "{models}"
    );
    assert!(!models.contains("other: number"), "{models}");
    assert!(models.contains("export interface Renamed"), "{models}");
    let client = project.read("client.ts");
    assert!(
        client.contains("get(alias: Renamed): Promise<Activity>"),
        "{client}"
    );
    assert!(
        client.contains("import { Activity, Renamed, StrengthActivity }"),
        "{client}"
    );
}

#[test]
fn types_reached_through_other_types_are_generated() {
    let project = Project::new(&[
        (
            "dto/inner.rs",
            "pub struct Inner { pub id: u16 }\npub enum Kind { A, B }",
        ),
        (
            "dto/mod.rs",
            "mod inner;\npub use inner::*;\npub struct Outer { pub inner: Vec<Inner>, pub kind: Kind }",
        ),
        (
            "lib.rs",
            "use crate::dto::Outer;\n#[tauri::command]\npub fn get() -> Outer { todo!() }",
        ),
    ]);
    project.build();

    let models = project.read("models.ts");
    for item in ["interface Inner", "enum Kind", "interface Outer"] {
        assert!(models.contains(item), "{item} missing in {models}");
    }
}

#[test]
fn unsupported_fields_are_left_out() {
    let project = Project::new(&[(
        "lib.rs",
        "
        pub struct Dto { pub id: u16, pub shared: Arc<String>, pub list: Vec<Box<u8>>, marker: PhantomData<u8> }
        #[tauri::command]
        pub fn get() -> Dto { todo!() }
        ",
    )]);
    project.build();

    assert!(
        project
            .read("models.ts")
            .contains("export interface Dto {\n  id: number;\n}")
    );
}

#[test]
fn two_types_with_the_same_name_reaching_the_frontend_fail() {
    let project = Project::new(&[
        ("a.rs", "pub struct Dto { pub a: u16 }"),
        ("b.rs", "pub struct Dto { pub b: u16 }"),
        (
            "first.rs",
            "use crate::a::Dto;\n#[tauri::command]\npub fn first() -> Dto { todo!() }",
        ),
        (
            "second.rs",
            "use crate::b::Dto;\n#[tauri::command]\npub fn second(dto: Dto) {}",
        ),
    ]);

    let err = project.build_error();
    assert!(err.contains("Two types named 'Dto'"), "{err}");
    assert!(
        err.contains("src-tauri/src/a.rs") && err.contains("src-tauri/src/b.rs"),
        "{err}"
    );
}

#[test]
fn an_unparsable_file_fails_with_its_location() {
    let project = Project::new(&[("lib.rs", "pub fn ok() {}"), ("broken.rs", "pub fn (")]);

    let err = project.build_error();
    assert!(err.contains("broken.rs:1:"), "{err}");
}

#[test]
fn unchanged_files_are_not_written_again() {
    let project = Project::new(&[(
        "lib.rs",
        "pub struct Dto { pub id: u16 }\n#[tauri::command]\npub fn get() -> Dto { todo!() }",
    )]);
    project.build();
    let modified = |name| fs::metadata(project.out(name)).unwrap().modified().unwrap();
    let before = ["models.ts", "client.ts", "listener.ts"].map(modified);

    std::thread::sleep(std::time::Duration::from_millis(20));
    project.build();

    assert_eq!(
        before,
        ["models.ts", "client.ts", "listener.ts"].map(modified)
    );
}

#[test]
fn only_registered_commands_and_their_types_are_generated() {
    let project = Project::new(&[
        (
            "logic/commands.rs",
            "
            pub struct Used { pub id: u16 }
            pub struct Unused { pub id: u16 }
            #[tauri::command]
            pub fn imported() -> Used { todo!() }
            #[tauri::command]
            pub fn by_path() {}
            #[tauri::command]
            pub fn forgotten() -> Unused { todo!() }
            ",
        ),
        (
            "lib.rs",
            "
            use crate::logic::commands::imported;
            pub fn run() {
                tauri::Builder::default().invoke_handler(tauri::generate_handler![
                    imported,
                    logic::commands::by_path,
                ]);
            }
            ",
        ),
    ]);
    project.build();

    let client = project.read("client.ts");
    assert!(client.contains("imported(): Promise<Used>"), "{client}");
    assert!(client.contains("byPath(): Promise<void>"), "{client}");
    assert!(!client.contains("forgotten"), "{client}");
    let models = project.read("models.ts");
    assert!(models.contains("interface Used"), "{models}");
    assert!(!models.contains("Unused"), "{models}");
}

#[test]
fn commands_registered_through_a_re_export_are_found_by_name() {
    let project = Project::new(&[
        (
            "logic/commands.rs",
            "#[tauri::command]\npub fn reexported() {}\n#[tauri::command]\npub fn other() {}",
        ),
        ("logic/mod.rs", "pub mod commands;\npub use commands::*;"),
        (
            "lib.rs",
            "pub fn run() { tauri::Builder::default().invoke_handler(tauri::generate_handler![logic::reexported]); }",
        ),
    ]);
    project.build();

    let client = project.read("client.ts");
    assert!(client.contains("reexported()"), "{client}");
    assert!(!client.contains("other()"), "{client}");
}

#[test]
fn field_names_follow_rename_and_rename_all() {
    let project = Project::new(&[(
        "lib.rs",
        r#"
        #[serde(rename_all = "camelCase")]
        pub struct Dto { pub first_name: u16, #[serde(rename = "LAST")] pub last_name: u16, pub r#type: u8 }
        #[serde(rename_all(serialize = "kebab-case"))]
        pub struct Kebab { pub some_field: u16 }
        #[tauri::command]
        pub fn get() -> (Dto, Kebab) { todo!() }
        "#,
    )]);
    project.build();

    let models = project.read("models.ts");
    assert!(
        models.contains(
            "export interface Dto {\n  LAST: number;\n  firstName: number;\n  type: number;\n}"
        ),
        "{models}"
    );
    assert!(models.contains("  \"some-field\": number;"), "{models}");
}

#[test]
fn fields_are_left_out_or_optional_as_the_json_of_each_way() {
    let project = Project::new(&[(
        "lib.rs",
        r#"
        pub struct Out {
            #[serde(skip)] pub hidden: u16,
            #[serde(skip_serializing)] pub write_only: u16,
            #[serde(skip_serializing_if = "Option::is_none")] pub maybe: Option<u16>,
            #[serde(default)] pub defaulted: u16,
        }
        pub struct In {
            #[serde(skip_deserializing)] pub read_only: u16,
            #[serde(default)] pub defaulted: u16,
            pub required: u16,
        }
        #[serde(default)]
        pub struct AllDefault { pub a: u16 }
        pub struct Both {
            #[serde(default)] pub defaulted: u16,
            #[serde(skip_serializing)] pub write_only: u16,
        }
        #[tauri::command]
        pub fn get() -> Out { todo!() }
        #[tauri::command]
        pub fn set(input: In, all: AllDefault, both: Both) -> Both { todo!() }
        "#,
    )]);
    project.build();

    let models = project.read("models.ts");
    for expected in [
        "export interface Out {\n  defaulted: number;\n  maybe?: number | null;\n}",
        "export interface In {\n  defaulted?: number;\n  required: number;\n}",
        "export interface AllDefault {\n  a?: number;\n}",
        "export interface Both {\n  defaulted: number;\n  write_only?: number;\n}",
    ] {
        assert!(models.contains(expected), "{expected} missing in {models}");
    }
}

#[test]
fn enums_follow_their_serde_representation() {
    let project = Project::new(&[(
        "lib.rs",
        r#"
        pub struct Inner { pub id: u16 }
        #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
        pub enum Plain { FirstOne, #[serde(rename = "two")] Second, #[serde(skip)] Hidden }
        pub enum External { Unit, New(u16), Pair(u16, String), Named { some_id: u16 } }
        #[serde(tag = "type", rename_all = "camelCase")]
        pub enum Internal { Unit, New(Inner), Named { id: u16 } }
        #[serde(tag = "t", content = "c")]
        pub enum Adjacent { Unit, New(u16) }
        #[serde(untagged)]
        pub enum Untagged { Unit, New(u16), Named { id: u16 } }
        #[tauri::command]
        pub fn get() -> (Plain, External, Internal, Adjacent, Untagged) { todo!() }
        "#,
    )]);
    project.build();

    let models = project.read("models.ts");
    for expected in [
        "export enum Plain {\n\tFirstOne = \"FIRST_ONE\",\n\tSecond = \"two\",\n}",
        "export type External =\n  | \"Unit\"\n  | { New: number }\n  | { Pair: [number, string] }\n  | { Named: { some_id: number } };",
        "export type Internal =\n  | { type: \"unit\" }\n  | ({ type: \"new\" } & Inner)\n  | { type: \"named\"; id: number };",
        "export type Adjacent =\n  | { t: \"Unit\" }\n  | { t: \"New\"; c: number };",
        "export type Untagged =\n  | null\n  | number\n  | { id: number };",
        "export interface Inner",
    ] {
        assert!(models.contains(expected), "{expected} missing in {models}");
    }
}

#[test]
fn tuple_newtype_transparent_and_flattened_structs() {
    let project = Project::new(&[(
        "lib.rs",
        r#"
        pub struct Id(pub u16);
        pub struct Pair(pub u16, pub String);
        #[serde(transparent)]
        pub struct Wrapper { pub value: String }
        pub struct Base { pub id: u16 }
        pub struct Extra { pub note: String }
        pub struct Child { #[serde(flatten)] pub base: Base, #[serde(flatten)] pub extra: Option<Extra>, pub name: String }
        #[tauri::command]
        pub fn get() -> (Id, Pair, Wrapper, Child) { todo!() }
        "#,
    )]);
    project.build();

    let models = project.read("models.ts");
    for expected in [
        "export type Id = number;",
        "export type Pair = [number, string];",
        "export type Wrapper = string;",
        "export interface Child extends Base, Partial<Extra> {\n  name: string;\n}",
        "export interface Base",
        "export interface Extra",
    ] {
        assert!(models.contains(expected), "{expected} missing in {models}");
    }
}

#[test]
fn command_arguments_are_named_as_tauri_reads_them() {
    let project = Project::new(&[(
        "lib.rs",
        r#"
        #[tauri::command]
        pub fn camel(activity_id: u32, limit: u16) {}
        #[tauri::command(rename_all = "snake_case")]
        pub fn snake(activity_id: u32) {}
        "#,
    )]);
    project.build();

    let client = project.read("client.ts");
    assert!(
        client.contains("camel(activityId: number, limit: number)"),
        "{client}"
    );
    assert!(
        client.contains("inner_invoke(\"camel\", { activityId, limit })"),
        "{client}"
    );
    assert!(client.contains("snake(activityId: number)"), "{client}");
    assert!(
        client.contains("inner_invoke(\"snake\", { activity_id: activityId })"),
        "{client}"
    );
}
