#![allow(dead_code, unused_variables)]

use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
};

use tauri_rs_ts_ipc::Generated;

/// The panic message of a render expected to fail
fn render_error(render: impl FnOnce() -> Generated) -> String {
    let err = catch_unwind(AssertUnwindSafe(render)).expect_err("the render must fail");
    err.downcast_ref::<String>()
        .cloned()
        .or_else(|| err.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap()
}

fn assert_contains(content: &str, expected: &[&str]) {
    for expected in expected {
        assert!(
            content.contains(expected),
            "{expected:?} missing in\n{content}"
        );
    }
}

mod containers {
    use std::collections::{BTreeSet, HashMap, HashSet};

    #[tauri_rs_ts_ipc::model(serialize)]
    pub struct Dto {
        pub ids: HashSet<u16>,
        pub sorted: BTreeSet<String>,
        pub maybe: Option<Option<u8>>,
        pub unions: Vec<Option<u8>>,
        pub map: HashMap<String, Vec<u32>>,
        pub boxed: Box<u8>,
        pub pair: (u8, String),
        pub array: [f32; 2],
    }

    #[tauri_rs_ts_ipc::command]
    pub fn get_containers() -> Result<Dto, String> {
        todo!()
    }

    tauri_rs_ts_ipc::ipc! { commands: [get_containers], runtime: tauri::test::MockRuntime }
}

#[test]
fn standard_types_are_written_as_serde_does() {
    let generated = containers::bindings().render();
    assert_contains(
        &generated.models,
        &[
            "  ids: number[];",
            "  sorted: string[];",
            "  maybe: number | null;",
            "  unions: (number | null)[];",
            "  map: Record<string, number[]>;",
            "  boxed: number;",
            "  pair: [number, string];",
            "  array: number[];",
        ],
    );
    assert_contains(&generated.client, &["getContainers(): Promise<Dto>"]);
}

#[test]
fn locations_are_relative_to_the_project_and_have_no_line() {
    let generated = containers::bindings().render();
    let location = "// From tauri-rs-ts-ipc/tests/generation.rs\n";
    assert_contains(&generated.models, &[location]);
    assert_contains(&generated.client, &[location]);
}

mod events {
    use tauri_rs_ts_ipc::TsEvent;

    #[derive(Clone)]
    #[tauri_rs_ts_ipc::model(serialize)]
    pub struct Device {
        pub id: u16,
    }

    #[derive(TsEvent)]
    pub struct StartLoading;

    #[derive(TsEvent)]
    pub struct DeviceConnected(pub Device);

    #[derive(TsEvent)]
    pub struct AddedWorkoutSteps(pub Vec<u16>);

    #[derive(TsEvent)]
    #[ts(rename = "renamed")]
    pub struct Other(pub Option<String>);

    /// A payload with fields is a `#[model]` type wrapped by the event
    #[tauri_rs_ts_ipc::model(serialize)]
    pub struct ProgressDto {
        pub done: u16,
        pub total: u16,
    }

    #[derive(TsEvent)]
    pub struct Progress(pub ProgressDto);

    tauri_rs_ts_ipc::ipc! {
        events: [StartLoading, DeviceConnected, AddedWorkoutSteps, Other, Progress],
        runtime: tauri::test::MockRuntime,
    }
}

#[test]
fn events_are_types_of_their_own() {
    use tauri_rs_ts_ipc::TsEvent;

    let generated = events::bindings().render();
    assert_contains(
        &generated.listener,
        &[
            "import { Device, ProgressDto } from \"./models\";",
            "onStartLoading(callback: () => void)",
            "inner_listen<undefined>(\"start_loading\", callback)",
            "onDeviceConnected(callback: (payload: Device) => void)",
            "inner_listen<Device>(\"device_connected\", callback)",
            "onAddedWorkoutSteps(callback: (payload: number[]) => void)",
            "onRenamed(callback: (payload: string | null) => void)",
            "onProgress(callback: (payload: ProgressDto) => void)",
        ],
    );
    assert_contains(
        &generated.models,
        &[
            "export interface Device {\n  id: number;\n}",
            "export interface ProgressDto {\n  done: number;\n  total: number;\n}",
        ],
    );
    assert_eq!(events::Other::NAME, "renamed");
    assert_eq!(events::StartLoading::NAME, "start_loading");
}

#[test]
fn emit_sends_the_payload_as_serde_writes_it() {
    use std::sync::{Arc, Mutex};

    use tauri::Listener;
    use tauri_rs_ts_ipc::TsEvent;

    let app = tauri::test::mock_app();
    let received = Arc::new(Mutex::new(Vec::new()));
    for name in [
        events::DeviceConnected::NAME,
        events::Progress::NAME,
        events::StartLoading::NAME,
    ] {
        let received = received.clone();
        app.listen_any(name, move |event| {
            received.lock().unwrap().push(event.payload().to_string());
        });
    }

    events::DeviceConnected(events::Device { id: 7 })
        .emit(app.handle())
        .unwrap();
    events::Progress(events::ProgressDto { done: 1, total: 2 })
        .emit(app.handle())
        .unwrap();
    events::StartLoading.emit(app.handle()).unwrap();

    assert_eq!(
        *received.lock().unwrap(),
        ["{\"id\":7}", "{\"done\":1,\"total\":2}", "null"]
    );
}

mod clashing_events {
    use tauri_rs_ts_ipc::TsEvent;

    #[derive(TsEvent)]
    #[ts(rename = "changed")]
    pub struct First(pub u16);

    #[derive(TsEvent)]
    #[ts(rename = "changed")]
    pub struct Second(pub String);

    tauri_rs_ts_ipc::ipc! { events: [First, Second], runtime: tauri::test::MockRuntime }
}

#[test]
fn an_event_declared_with_two_payloads_fails() {
    let err = render_error(|| clashing_events::bindings().render());
    assert!(err.contains("Event 'changed'"), "{err}");
}

mod nested {
    pub mod dto {

        #[tauri_rs_ts_ipc::model]
        pub struct Inner {
            pub id: u16,
        }

        #[tauri_rs_ts_ipc::model]
        pub enum Kind {
            A,
            B,
        }

        #[tauri_rs_ts_ipc::model]
        pub struct Outer {
            pub inner: Vec<Inner>,
            pub kind: Kind,
            pub children: Vec<Outer>,
        }

        #[tauri_rs_ts_ipc::model]
        pub struct Unused {
            pub id: u16,
        }
    }

    pub mod commands {
        use super::dto::Outer as Alias;

        #[tauri_rs_ts_ipc::command]
        pub fn get(name: &str, outer: super::dto::Inner) -> Alias {
            todo!()
        }

        #[tauri_rs_ts_ipc::command]
        pub fn forgotten() -> super::dto::Unused {
            todo!()
        }
    }

    tauri_rs_ts_ipc::ipc! { commands: [commands::get], runtime: tauri::test::MockRuntime }
}

#[test]
fn types_reached_through_others_are_declared_by_their_real_name() {
    let generated = nested::bindings().render();
    assert_contains(
        &generated.models,
        &[
            "interface Inner",
            "enum Kind",
            "interface Outer",
            "  children: Outer[];",
        ],
    );
    assert!(!generated.models.contains("Unused"), "{}", generated.models);
    assert_contains(
        &generated.client,
        &[
            "import { Inner, Outer } from \"./models\";",
            "get(name: string, outer: Inner): Promise<Outer>",
        ],
    );
    assert!(
        !generated.client.contains("forgotten"),
        "{}",
        generated.client
    );
}

mod same_name {
    pub mod a {
        #[tauri_rs_ts_ipc::model(serialize)]
        pub struct Dto {
            pub a: u16,
        }
    }

    pub mod b {
        #[tauri_rs_ts_ipc::model(deserialize)]
        pub struct Dto {
            pub b: u16,
        }
    }

    #[tauri_rs_ts_ipc::command]
    pub fn first() -> a::Dto {
        todo!()
    }

    #[tauri_rs_ts_ipc::command(trace = false)]
    pub fn second(dto: b::Dto) {}

    tauri_rs_ts_ipc::ipc! { commands: [first, second], runtime: tauri::test::MockRuntime }
}

#[test]
fn two_types_with_the_same_name_reaching_the_frontend_fail() {
    let err = render_error(|| same_name::bindings().render());
    assert!(err.contains("Two types named 'Dto'"), "{err}");
}

#[test]
fn unchanged_files_are_not_written_again() {
    let dir = std::env::temp_dir().join(format!("tauri-rs-ts-ipc-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let bindings = containers::bindings();
    bindings.export_to(&dir);
    let modified = |name| fs::metadata(dir.join(name)).unwrap().modified().unwrap();
    let before = ["models.ts", "client.ts", "listener.ts"].map(modified);

    std::thread::sleep(std::time::Duration::from_millis(20));
    bindings.export_to(&dir);

    assert_eq!(
        before,
        ["models.ts", "client.ts", "listener.ts"].map(modified)
    );
    let _ = fs::remove_dir_all(&dir);
}

mod renames {

    #[tauri_rs_ts_ipc::model(serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Dto {
        pub first_name: u16,
        #[serde(rename = "LAST")]
        pub last_name: u16,
        pub r#type: u8,
    }

    #[tauri_rs_ts_ipc::model(serialize)]
    #[serde(rename_all(serialize = "kebab-case"))]
    pub struct Kebab {
        pub some_field: u16,
    }

    #[tauri_rs_ts_ipc::command]
    pub fn get_renames() -> (Dto, Kebab) {
        todo!()
    }

    tauri_rs_ts_ipc::ipc! { commands: [get_renames], runtime: tauri::test::MockRuntime }
}

#[test]
fn field_names_follow_rename_and_rename_all() {
    let generated = renames::bindings().render();
    assert_contains(
        &generated.models,
        &[
            "export interface Dto {\n  LAST: number;\n  firstName: number;\n  type: number;\n}",
            "  \"some-field\": number;",
        ],
    );
}

mod presence {
    use std::marker::PhantomData;

    /// Not a `TsType`: only allowed where serde skips it
    #[derive(Default)]
    pub struct Opaque;

    #[tauri_rs_ts_ipc::model(serialize)]
    pub struct Out {
        #[serde(skip)]
        pub hidden: Opaque,
        #[serde(skip_serializing)]
        pub write_only: u16,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub maybe: Option<u16>,
        #[serde(default)]
        pub defaulted: u16,
        pub marker: PhantomData<u8>,
    }

    #[tauri_rs_ts_ipc::model(deserialize)]
    pub struct In {
        #[serde(skip_deserializing)]
        pub read_only: u16,
        #[serde(default)]
        pub defaulted: u16,
        pub required: u16,
    }

    #[derive(Default)]
    #[tauri_rs_ts_ipc::model(deserialize)]
    #[serde(default)]
    pub struct AllDefault {
        pub a: u16,
    }

    #[tauri_rs_ts_ipc::model]
    pub struct Both {
        #[serde(default)]
        pub defaulted: u16,
        #[serde(skip_serializing)]
        pub write_only: u16,
    }

    #[tauri_rs_ts_ipc::command]
    pub fn get_presence() -> Out {
        todo!()
    }

    #[tauri_rs_ts_ipc::command(trace = false)]
    pub fn set(input: In, all: AllDefault, both: Both) -> Both {
        todo!()
    }

    tauri_rs_ts_ipc::ipc! { commands: [get_presence, set], runtime: tauri::test::MockRuntime }
}

#[test]
fn fields_are_left_out_or_optional_as_the_json_of_each_way() {
    let generated = presence::bindings().render();
    assert_contains(
        &generated.models,
        &[
            "export interface Out {\n  defaulted: number;\n  maybe?: number | null;\n}",
            "export interface In {\n  defaulted?: number;\n  required: number;\n}",
            "export interface AllDefault {\n  a?: number;\n}",
            "export interface Both {\n  defaulted: number;\n  write_only?: number;\n}",
        ],
    );
}

mod enums {

    #[tauri_rs_ts_ipc::model(serialize)]
    pub struct Inner {
        pub id: u16,
    }

    #[tauri_rs_ts_ipc::model(serialize)]
    #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
    pub enum Plain {
        FirstOne,
        #[serde(rename = "two")]
        Second,
        #[serde(skip)]
        Hidden,
    }

    #[tauri_rs_ts_ipc::model(serialize)]
    pub enum External {
        Unit,
        New(u16),
        Pair(u16, String),
        Named { some_id: u16 },
    }

    #[tauri_rs_ts_ipc::model(serialize)]
    #[serde(tag = "type", rename_all = "camelCase")]
    pub enum Internal {
        Unit,
        New(Inner),
        Named { id: u16 },
    }

    #[tauri_rs_ts_ipc::model(serialize)]
    #[serde(tag = "t", content = "c")]
    pub enum Adjacent {
        Unit,
        New(u16),
    }

    #[tauri_rs_ts_ipc::model(serialize)]
    #[serde(untagged)]
    pub enum Untagged {
        Unit,
        New(u16),
        Named { id: u16 },
    }

    #[tauri_rs_ts_ipc::command]
    pub fn get_enums() -> (Plain, External, Internal, Adjacent, Untagged) {
        todo!()
    }

    tauri_rs_ts_ipc::ipc! { commands: [get_enums], runtime: tauri::test::MockRuntime }
}

#[test]
fn enums_follow_their_serde_representation() {
    let generated = enums::bindings().render();
    assert_contains(
        &generated.models,
        &[
            "export enum Plain {\n\tFirstOne = \"FIRST_ONE\",\n\tSecond = \"two\",\n}",
            "export type External =\n  | \"Unit\"\n  | { New: number }\n  | { Pair: [number, string] }\n  | { Named: { some_id: number } };",
            "export type Internal =\n  | { type: \"unit\" }\n  | ({ type: \"new\" } & Inner)\n  | { type: \"named\"; id: number };",
            "export type Adjacent =\n  | { t: \"Unit\" }\n  | { t: \"New\"; c: number };",
            "export type Untagged =\n  | null\n  | number\n  | { id: number };",
            "export interface Inner",
        ],
    );
}

mod shapes {

    #[tauri_rs_ts_ipc::model(serialize)]
    pub struct Id(pub u16);

    #[tauri_rs_ts_ipc::model(serialize)]
    pub struct Pair(pub u16, pub String);

    #[tauri_rs_ts_ipc::model(serialize)]
    #[serde(transparent)]
    pub struct Wrapper {
        pub value: String,
    }

    #[tauri_rs_ts_ipc::model(serialize)]
    pub struct Empty;

    #[tauri_rs_ts_ipc::model(serialize)]
    pub struct Base {
        pub id: u16,
    }

    #[tauri_rs_ts_ipc::model(serialize)]
    pub struct Extra {
        pub note: String,
    }

    #[tauri_rs_ts_ipc::model(serialize)]
    pub struct Child {
        #[serde(flatten)]
        pub base: Base,
        #[serde(flatten)]
        pub extra: Option<Extra>,
        pub name: String,
    }

    #[tauri_rs_ts_ipc::model(serialize)]
    pub struct Borrowed<'a> {
        pub name: &'a str,
    }

    #[tauri_rs_ts_ipc::command]
    pub fn get_shapes() -> (Id, Pair, Wrapper, Empty, Child, Borrowed<'static>) {
        todo!()
    }

    tauri_rs_ts_ipc::ipc! { commands: [get_shapes], runtime: tauri::test::MockRuntime }
}

#[test]
fn tuple_newtype_transparent_unit_and_flattened_structs() {
    let generated = shapes::bindings().render();
    assert_contains(
        &generated.models,
        &[
            "export type Id = number;",
            "export type Pair = [number, string];",
            "export type Wrapper = string;",
            "export type Empty = null;",
            "export interface Child extends Base, Partial<Extra> {\n  name: string;\n}",
            "export interface Base",
            "export interface Extra",
            "export interface Borrowed {\n  name: string;\n}",
        ],
    );
}

mod arguments {
    #[tauri_rs_ts_ipc::command]
    pub fn camel(activity_id: u32, limit: u16) {}

    #[tauri_rs_ts_ipc::command(rename_all = "snake_case", log_payload = false)]
    pub fn snake(activity_id: u32) {}

    /// Called too often to log it
    /// @dont_log
    #[tauri_rs_ts_ipc::command]
    pub async fn quiet<R: tauri::Runtime>(
        app: tauri::AppHandle<R>,
        window: tauri::Window<R>,
    ) -> Result<(), String> {
        Ok(())
    }

    tauri_rs_ts_ipc::ipc! { commands: [camel, snake, quiet], runtime: tauri::test::MockRuntime }
}

#[test]
fn command_arguments_are_named_as_tauri_reads_them() {
    let generated = arguments::bindings().render();
    assert_contains(
        &generated.client,
        &[
            "camel(activityId: number, limit: number): Promise<void>",
            "inner_invoke(\"camel\", { activityId, limit })",
            "snake(activityId: number)",
            "inner_invoke(\"snake\", { activity_id: activityId })",
            "quiet(): Promise<void>",
            "inner_invoke(\"quiet\"); ",
            "DONT_LOG_COMMANDS: string[] = [\"quiet\"];",
        ],
    );
}
