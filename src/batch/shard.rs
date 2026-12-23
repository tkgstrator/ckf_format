//! 1 行 1 局の Parquet から `ckf` 列だけを順に読む。

use std::fs::File;
use std::ops::ControlFlow;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use parquet::basic::{Compression, Type};
use parquet::column::reader::{ColumnReaderImpl, get_typed_column_reader};
use parquet::data_type::{ByteArray, ByteArrayType};
use parquet::file::metadata::ParquetMetaData;
use parquet::file::reader::{FileReader, SerializedFileReader};

const COLUMN: &str = "ckf";
/// 一度に取り出す行数。値はページのバッファを共有し、コピーされない。
const READ_ROWS: usize = 256;

/// 各行の値を、ファイル全体で 1 始まりの行番号とともに `emit` へ渡す。`Break` で打ち切る。
pub(super) fn read(path: &Path, mut emit: impl FnMut(u64, ByteArray) -> ControlFlow<()>) -> Result<()> {
    let file = File::open(path).context("cannot open file")?;
    let file_len = file.metadata().context("cannot read file")?.len();
    let reader = SerializedFileReader::new(file).context("invalid Parquet file")?;
    let column = find_column(reader.metadata())?;
    check_chunks(reader.metadata(), column, file_len)?;

    let mut row = 0;
    for index in 0..reader.num_row_groups() {
        let group = reader.get_row_group(index)?;
        let expected = u64::try_from(group.metadata().num_rows()).context("invalid row count")?;
        let values = get_typed_column_reader::<ByteArrayType>(group.get_column_reader(column)?);
        let first = row;
        if read_group(values, &mut row, &mut emit)?.is_break() {
            return Ok(());
        }
        ensure!(row - first == expected, "row group {index}: expected {expected} rows, found {}", row - first);
    }
    ensure!(u64::try_from(reader.metadata().file_metadata().num_rows()) == Ok(row), "Parquet row count mismatch");
    Ok(())
}

fn read_group(
    mut reader: ColumnReaderImpl<ByteArrayType>,
    row: &mut u64,
    emit: &mut impl FnMut(u64, ByteArray) -> ControlFlow<()>,
) -> Result<ControlFlow<()>> {
    let mut values = Vec::with_capacity(READ_ROWS);
    // required 列では使われず、空のまま。
    let mut levels = Vec::new();
    loop {
        levels.clear();
        let (rows, _, _) = reader
            .read_records(READ_ROWS, Some(&mut levels), None, &mut values)
            .with_context(|| format!("cannot read rows after row {row}"))?;
        if rows == 0 {
            return Ok(ControlFlow::Continue(()));
        }
        let mut present = values.drain(..);
        for i in 0..rows {
            *row += 1;
            let value = if levels.get(i) == Some(&0) { None } else { present.next() };
            let Some(value) = value else {
                bail!("row {row}: `{COLUMN}` is null");
            };
            if emit(*row, value).is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
    }
}

/// 最上位の binary 列 `ckf` の位置。
fn find_column(metadata: &ParquetMetaData) -> Result<usize> {
    let schema = metadata.file_metadata().schema_descr();
    let mut found = (0..schema.num_columns()).filter(|&i| schema.column(i).path().parts() == [COLUMN]);
    let index = found.next().with_context(|| format!("no `{COLUMN}` column"))?;
    ensure!(found.next().is_none(), "multiple `{COLUMN}` columns");
    let column = schema.column(index);
    ensure!(
        column.physical_type() == Type::BYTE_ARRAY && column.max_rep_level() == 0,
        "`{COLUMN}` column must be binary"
    );
    Ok(index)
}

/// 対応しない圧縮と、ファイル外を指すメタデータを読み始める前に拒否する。
fn check_chunks(metadata: &ParquetMetaData, column: usize, file_len: u64) -> Result<()> {
    for (index, group) in metadata.row_groups().iter().enumerate() {
        let chunk = group.column(column);
        ensure!(chunk.file_path().is_none(), "row group {index}: external column chunk");
        let compression = chunk.compression();
        ensure!(
            compression == Compression::UNCOMPRESSED,
            "`{COLUMN}` column must be UNCOMPRESSED, found {compression}"
        );
        let start = chunk.dictionary_page_offset().unwrap_or(chunk.data_page_offset());
        let end = u64::try_from(start).ok().zip(u64::try_from(chunk.compressed_size()).ok());
        let in_file = end.and_then(|(start, len)| start.checked_add(len)).is_some_and(|end| end <= file_len);
        ensure!(in_file, "row group {index}: `{COLUMN}` column is outside the file");
    }
    Ok(())
}
