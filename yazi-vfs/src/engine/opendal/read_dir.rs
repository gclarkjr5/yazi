use std::{io, sync::Arc};

use futures::TryStreamExt;
use hashbrown::HashSet;
use yazi_fs::{engine::{DirReader, FileHolder}, file::File};
use yazi_shared::{path::PathBufDyn, strand::StrandCow, url::{UrlBuf, UrlLike}};

use super::{Stat, error};
use crate::VfsFile;

pub struct ReadDir {
	dir:    Arc<UrlBuf>,
	lister: ::opendal::Lister,
	prefix: String,
	head:   Option<DirEntry>,

	// Zero-byte files are held back until the listing ends, and dropped if a
	// directory of the same name was listed: that's a directory marker blob
	dirs:  HashSet<String>,
	empty: Vec<DirEntry>,
	done:  bool,
}

impl DirReader for ReadDir {
	type Entry = DirEntry;

	async fn next(&mut self) -> io::Result<Option<Self::Entry>> {
		if let Some(entry) = self.head.take() {
			return Ok(Some(entry));
		}

		self.pull().await
	}
}

impl ReadDir {
	/// Fetches the first entry eagerly: OpenDAL listers are lazy, so a missing
	/// bucket or rejected credentials only surface on the first request, and
	/// errors from `next()` are not reported by the caller.
	pub(super) async fn new(
		dir: UrlBuf,
		lister: ::opendal::Lister,
		prefix: String,
	) -> io::Result<Self> {
		let mut me = Self {
			dir: Arc::new(dir),
			lister,
			prefix,
			head: None,
			dirs: Default::default(),
			empty: Default::default(),
			done: false,
		};
		me.head = me.pull().await?;
		Ok(me)
	}

	async fn pull(&mut self) -> io::Result<Option<DirEntry>> {
		while !self.done {
			let Some(entry) = self.lister.try_next().await.map_err(error)? else {
				self.done = true;
				break;
			};

			// The lister yields the listed directory itself as well
			if entry.path() == self.prefix {
				continue;
			}

			let name = entry.name().trim_end_matches('/');
			let stat = Stat::from((name, entry.metadata())).0;
			let entry = DirEntry { dir: self.dir.clone(), name: name.to_owned(), stat };

			if stat.is_dir() {
				self.dirs.insert(entry.name.clone());
			} else if stat.len == 0 {
				self.empty.push(entry);
				continue;
			}
			return Ok(Some(entry));
		}

		while let Some(entry) = self.empty.pop() {
			if !self.dirs.contains(&entry.name) {
				return Ok(Some(entry));
			}
		}
		Ok(None)
	}
}

// --- Entry
pub struct DirEntry {
	dir:  Arc<UrlBuf>,
	name: String,
	stat: yazi_fs::stat::Stat,
}

impl FileHolder for DirEntry {
	async fn file(&self) -> io::Result<File> { Ok(File::from_follow(self.url(), self.stat).await) }

	async fn file_type(&self) -> io::Result<yazi_fs::stat::StatType> { Ok(*self.stat.mode) }

	async fn metadata(&self) -> io::Result<yazi_fs::stat::Stat> { Ok(self.stat) }

	fn name(&self) -> StrandCow<'_> { self.name.as_str().into() }

	fn path(&self) -> PathBufDyn { self.url().loc().into() }

	fn url(&self) -> UrlBuf {
		self.dir.try_join(&self.name).expect("entry name is a valid component of the OpenDAL URL")
	}
}
