@0xdc8225bf8f1ee3ce;

struct NavItemData {
    icon  @0 :Text;
    label @1 :Text;
    route @2 :Text;
}

struct AppState {
    schemaVersion @0 :UInt32 = 1;
    navBarItems   @1 :List(NavItemData);
    lastActiveRoute @2 :Text;
}
