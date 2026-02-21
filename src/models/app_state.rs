use std::{
    collections::HashMap,
    io::{BufReader, Cursor},
};

use crate::{
    models::generated::app_state_capnp,
    router::nav_item::NavItemData,
    veilid::table_store,
};
use anyhow::Result;
use recapn::{
    io,
    io::StreamOptions,
    message::{Message, Reader as MessageReader, ReaderOptions},
};

const APP_STATE_TABLE: &str = "oo_app_state";
const APP_STATE_COLS: u32 = 1;
const COL_STATE: u32 = 0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppState {
    pub nav_bar_items: Vec<NavItemData>,
    pub favorite_route: String,
}

impl AppState {
    pub async fn hydrate(username: &str, canonical_items: &[NavItemData]) -> Result<Self> {
        let bytes = table_store::load_opt(
            APP_STATE_TABLE,
            APP_STATE_COLS,
            COL_STATE,
            username.as_bytes(),
        )
        .await?;

        let Some(bytes) = bytes else {
            return Ok(Self {
                nav_bar_items: canonical_items.to_vec(),
                favorite_route: String::new(),
            });
        };

        let message = io::read_from_packed_stream(
            BufReader::new(Cursor::new(&bytes)),
            StreamOptions::default(),
        )?;
        let reader = MessageReader::new(&message, ReaderOptions::default());
        let root = reader.read_as_struct::<app_state_capnp::AppState>();

        let nav_items = root.nav_bar_items().get();
        let mut db_map: HashMap<String, NavItemData> = (0..nav_items.len())
            .filter_map(|i| {
                let item = nav_items.at(i);
                let data = NavItemData {
                    icon: item.icon().get().as_str().ok()?.to_string(),
                    label: item.label().get().as_str().ok()?.to_string(),
                    route: item.route().get().as_str().ok()?.to_string(),
                };
                Some((data.label.clone(), data))
            })
            .collect();

        let favorite_route = root
            .favorite_route()
            .get()
            .as_str()
            .unwrap_or_default()
            .to_string();

        let reconciled: Vec<NavItemData> = canonical_items
            .iter()
            .map(|canonical| {
                if let Some(mut db_item) = db_map.remove(&canonical.label) {
                    db_item.route.clone_from(&canonical.route);
                    db_item
                } else {
                    canonical.clone()
                }
            })
            .collect();

        Ok(Self {
            nav_bar_items: reconciled,
            favorite_route,
        })
    }

    pub async fn persist(&self, username: &str) -> Result<()> {
        let buf = self.to_capnp()?;

        table_store::store(
            APP_STATE_TABLE,
            APP_STATE_COLS,
            COL_STATE,
            username.as_bytes(),
            &buf,
        )
        .await?;

        Ok(())
    }

    fn to_capnp(&self) -> Result<Vec<u8>> {
        let mut message = Message::global();
        let mut builder = message.builder();
        let mut root = builder.by_ref().init_struct_root::<app_state_capnp::AppState>();

        let len = u32::try_from(self.nav_bar_items.len()).unwrap_or(u32::MAX);
        let mut items_builder = root.nav_bar_items().init(len);
        for (i, item) in self.nav_bar_items.iter().enumerate() {
            let idx = u32::try_from(i).unwrap_or(u32::MAX);
            let mut item_builder = items_builder.at(idx).get();
            item_builder.icon().set_str(&item.icon);
            item_builder.label().set_str(&item.label);
            item_builder.route().set_str(&item.route);
        }

        root.favorite_route().set_str(&self.favorite_route);

        let mut buf = Vec::new();
        io::write_message_packed(&mut buf, &builder.segments())?;

        Ok(buf)
    }
}
