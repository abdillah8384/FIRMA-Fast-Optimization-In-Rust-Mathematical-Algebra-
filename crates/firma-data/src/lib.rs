//! FIRMA Big Data & Real-Time Data Stream Ingestion Engine
//! Inspired by GAMS Connect and AMPL Data Connectors.
//!
//! Provides:
//! - Out-of-core chunked streaming CSV/TSV & NDJSON/JSONL readers with Welford online stats
//! - Group-by aggregation & reservoir sampling for million-row industrial datasets
//! - Sliding & tumbling window real-time telemetry buffers with integrated Hampel/Kalman denoising

pub mod bigdata;
pub mod streams;

pub use bigdata::{
    aggregate_csv_stream, aggregate_ndjson_stream, BigDataSummary, ColumnAggregate,
    ConnectorKind, DataConnectorSpec, GroupAggregate, StreamingStats,
};
pub use streams::{
    StreamEvent, StreamPipeline, StreamWindowConfig, WindowSnapshot,
};
