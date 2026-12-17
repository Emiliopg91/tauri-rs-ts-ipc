//! `TsType` of the standard types, as serde writes them

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    rc::Rc,
    sync::Arc,
};

use crate::{Direction, Registry, TsType};

macro_rules! primitive {
    ($ts:literal: $($ty:ty),+) => {
        $(
            impl TsType for $ty {
                fn ts_ref() -> String {
                    $ts.to_string()
                }
            }
        )+
    };
}

primitive!("boolean": bool);
primitive!("number": i8, i16, i32, isize, u8, u16, u32, u64, usize, f32, f64);
primitive!("string": i64, str, String, char);
primitive!("void": ());

/// A type written as the one it holds
macro_rules! transparent {
    ($($ty:ident),+) => {
        $(
            impl<T: TsType + ?Sized> TsType for $ty<T> {
                fn ts_ref() -> String {
                    T::ts_ref()
                }
                fn ts_flatten() -> String {
                    T::ts_flatten()
                }
                fn ts_names(names: &mut BTreeSet<&'static str>) {
                    T::ts_names(names)
                }
                fn ts_register(registry: &mut Registry, dir: Direction) {
                    T::ts_register(registry, dir)
                }
            }
        )+
    };
}

transparent!(Box, Arc, Rc);

impl<T: TsType + ?Sized> TsType for &T {
    fn ts_ref() -> String {
        T::ts_ref()
    }
    fn ts_flatten() -> String {
        T::ts_flatten()
    }
    fn ts_names(names: &mut BTreeSet<&'static str>) {
        T::ts_names(names)
    }
    fn ts_register(registry: &mut Registry, dir: Direction) {
        T::ts_register(registry, dir)
    }
}

impl<T: TsType + ?Sized> TsType for &mut T {
    fn ts_ref() -> String {
        T::ts_ref()
    }
    fn ts_flatten() -> String {
        T::ts_flatten()
    }
    fn ts_names(names: &mut BTreeSet<&'static str>) {
        T::ts_names(names)
    }
    fn ts_register(registry: &mut Registry, dir: Direction) {
        T::ts_register(registry, dir)
    }
}

impl<T: TsType + ToOwned + ?Sized> TsType for Cow<'_, T> {
    fn ts_ref() -> String {
        T::ts_ref()
    }
    fn ts_flatten() -> String {
        T::ts_flatten()
    }
    fn ts_names(names: &mut BTreeSet<&'static str>) {
        T::ts_names(names)
    }
    fn ts_register(registry: &mut Registry, dir: Direction) {
        T::ts_register(registry, dir)
    }
}

/// `T[]`, with the parentheses a union needs
fn array_of<T: TsType + ?Sized>() -> String {
    let item = T::ts_ref();
    if item.contains('|') {
        format!("({item})[]")
    } else {
        format!("{item}[]")
    }
}

/// A sequence: serde writes sets as arrays too
macro_rules! sequence {
    ($($ty:ty => [$($generics:tt)*]),+) => {
        $(
            impl<$($generics)*> TsType for $ty {
                fn ts_ref() -> String {
                    array_of::<T>()
                }
                fn ts_names(names: &mut BTreeSet<&'static str>) {
                    T::ts_names(names)
                }
                fn ts_register(registry: &mut Registry, dir: Direction) {
                    T::ts_register(registry, dir)
                }
            }
        )+
    };
}

sequence!(
    Vec<T> => [T: TsType],
    VecDeque<T> => [T: TsType],
    [T] => [T: TsType],
    [T; N] => [T: TsType, const N: usize],
    HashSet<T, S> => [T: TsType, S],
    BTreeSet<T> => [T: TsType]
);

macro_rules! map {
    ($($ty:ty => [$($generics:tt)*]),+) => {
        $(
            impl<$($generics)*> TsType for $ty {
                fn ts_ref() -> String {
                    format!("Record<{}, {}>", K::ts_ref(), V::ts_ref())
                }
                fn ts_names(names: &mut BTreeSet<&'static str>) {
                    K::ts_names(names);
                    V::ts_names(names);
                }
                fn ts_register(registry: &mut Registry, dir: Direction) {
                    K::ts_register(registry, dir);
                    V::ts_register(registry, dir);
                }
            }
        )+
    };
}

map!(
    HashMap<K, V, S> => [K: TsType, V: TsType, S],
    BTreeMap<K, V> => [K: TsType, V: TsType]
);

impl<T: TsType> TsType for Option<T> {
    fn ts_ref() -> String {
        let inner = T::ts_ref();
        // Option<Option<T>> is still a single null in JSON
        if inner.ends_with(" | null") {
            inner
        } else {
            format!("{inner} | null")
        }
    }
    fn ts_flatten() -> String {
        format!("Partial<{}>", T::ts_ref())
    }
    fn ts_names(names: &mut BTreeSet<&'static str>) {
        T::ts_names(names)
    }
    fn ts_register(registry: &mut Registry, dir: Direction) {
        T::ts_register(registry, dir)
    }
}

/// The result of a command: the frontend gets the value, the error rejects the promise
impl<T: TsType, E> TsType for Result<T, E> {
    fn ts_ref() -> String {
        T::ts_ref()
    }
    fn ts_names(names: &mut BTreeSet<&'static str>) {
        T::ts_names(names)
    }
    fn ts_register(registry: &mut Registry, dir: Direction) {
        T::ts_register(registry, dir)
    }
}

macro_rules! tuple {
    ($($name:ident),+) => {
        impl<$($name: TsType),+> TsType for ($($name,)+) {
            fn ts_ref() -> String {
                format!("[{}]", [$($name::ts_ref()),+].join(", "))
            }
            fn ts_names(names: &mut BTreeSet<&'static str>) {
                $($name::ts_names(names);)+
            }
            fn ts_register(registry: &mut Registry, dir: Direction) {
                $($name::ts_register(registry, dir);)+
            }
        }
    };
}

tuple!(A);
tuple!(A, B);
tuple!(A, B, C);
tuple!(A, B, C, D);
tuple!(A, B, C, D, E);
tuple!(A, B, C, D, E, F);
tuple!(A, B, C, D, E, F, G);
tuple!(A, B, C, D, E, F, G, H);
