use super::{PtyHandle, PtyHolder};

#[test]
fn the_trait_object_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync + ?Sized>() {}
    assert_send_sync::<dyn PtyHolder>();
    assert_send_sync::<PtyHandle>();
}
