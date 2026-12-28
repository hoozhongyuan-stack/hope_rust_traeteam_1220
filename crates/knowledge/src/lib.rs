//! 模块 11 企业知识库（B5-S2）。
//! 依赖：希望核心/数据库/身份/CRM/审批流程；不依赖语义向量表（kb_embedding 范围外）。

pub mod access;
pub mod defs;
pub mod models;
pub mod query;
pub mod sanitize;
pub mod service;
pub mod worker;
