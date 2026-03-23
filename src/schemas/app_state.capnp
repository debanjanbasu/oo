@0xdc8225bf8f1ee3ce;

struct NavItemData {
    icon  @0 :Text;
    label @1 :Text;
    route @2 :Text;
}

struct AppState {
    navBarItems   @0 :List(NavItemData);
    lastActiveRoute @1 :Text;
    schemaVersion @2 :UInt32 = 1;
}
