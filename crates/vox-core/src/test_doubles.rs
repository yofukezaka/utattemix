//! vox-core と vox-app の両方のテストが使う偽物。 機能 `test-hooks` を有効にしたときと、vox-core 自身のテストでだけ作る
//! (本番のビルドには入らない)。 `test-hooks` だけを有効にしたビルドでは `[dev-dependencies]` を使えないので、このモジュールの
//! 中では使わない (`mod tests` を除く)。

pub mod autosave_fs;
pub mod clock;
pub mod model_transport;
pub mod project_fs;
pub mod separation;
pub mod stop;
