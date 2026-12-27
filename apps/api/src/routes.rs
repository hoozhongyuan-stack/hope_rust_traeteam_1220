use axum::Router;
use axum::middleware;
use axum::routing::{get, patch, post, put};

use crate::handlers::{
    auth, b2, b2_ops, b3, finance, finance_s2, finance_s3, iam, project, public, records, settings,
    sites, ticket, workflow,
};
use crate::middleware::request_context;
use crate::state::AppState;

pub fn router(state: AppState) -> Router {
    Router::new()
        // 健康检查
        .route("/api/v1/ops/health", get(settings::health))
        .route("/api/v1/ops/readiness", get(settings::readiness))
        // 认证
        .route("/api/v1/auth/sessions", post(auth::login))
        .route("/api/v1/auth/sessions/verify", post(auth::verify_mfa))
        .route("/api/v1/auth/logout", post(auth::logout))
        .route("/api/v1/auth/me", get(auth::me))
        .route("/api/v1/auth/csrf", get(auth::csrf))
        .route(
            "/api/v1/auth/password/complete",
            post(auth::complete_password),
        )
        .route(
            "/api/v1/auth/site-codes/exchange",
            post(auth::exchange_site_code),
        )
        // 模块 09：组织、员工、角色、规则、交接、账号
        .route("/api/v1/staff/departments", post(iam::create_dept))
        .route(
            "/api/v1/staff/records/org-dept/{id}",
            get(records::get_org_dept).patch(iam::update_dept),
        )
        .route(
            "/api/v1/staff/records/org-position/{id}",
            get(records::get_org_position),
        )
        .route(
            "/api/v1/staff/departments/{id}/parent",
            patch(iam::reparent_dept),
        )
        .route("/api/v1/staff/departments/{id}/heads", post(iam::set_head))
        .route("/api/v1/staff/positions", post(iam::create_position))
        .route(
            "/api/v1/staff/positions/{id}/roles",
            put(iam::position_roles),
        )
        .route("/api/v1/staff/employees", post(iam::create_employee))
        .route(
            "/api/v1/staff/records/org-employee/{id}",
            get(records::get_org_employee).patch(iam::update_employee),
        )
        .route(
            "/api/v1/staff/employees/{id}/assignments",
            post(iam::create_assignment),
        )
        .route(
            "/api/v1/staff/employees/{id}/account",
            post(iam::create_account),
        )
        .route(
            "/api/v1/staff/accounts/{id}/reset",
            post(iam::reset_account),
        )
        .route(
            "/api/v1/staff/accounts/{id}/disable",
            post(iam::disable_account),
        )
        .route(
            "/api/v1/staff/accounts/{id}/bindings",
            post(iam::create_binding),
        )
        .route("/api/v1/staff/roles", post(iam::create_role))
        .route(
            "/api/v1/staff/records/iam-role/{id}",
            get(records::get_iam_role).patch(iam::update_role),
        )
        .route("/api/v1/staff/access-rules", post(iam::create_rule))
        .route("/api/v1/staff/access-checks", post(iam::access_check))
        .route("/api/v1/staff/handovers", post(iam::create_handover))
        .route(
            "/api/v1/staff/sessions/{id}/revoke",
            post(iam::revoke_session),
        )
        .route("/api/v1/staff/sessions", get(iam::list_sessions))
        .route("/api/v1/portal/contexts", get(iam::contexts))
        .route("/api/v1/portal/context", post(iam::switch_context))
        .route("/api/v1/portal/site-codes", post(iam::issue_site_code))
        .route("/api/v1/portal/me/profile", patch(iam::me_profile))
        .route(
            "/api/v1/staff/actions/org-dept/{id}/{action}",
            post(iam::transition_dept),
        )
        .route(
            "/api/v1/staff/actions/org-position/{id}/{action}",
            post(iam::transition_position),
        )
        .route(
            "/api/v1/staff/actions/org-employee/{id}/{action}",
            post(iam::transition_employee),
        )
        .route(
            "/api/v1/staff/actions/org-handover/{id}/{action}",
            post(iam::transition_handover),
        )
        .route(
            "/api/v1/staff/actions/org-handover-item/{id}/{action}",
            post(iam::transition_handover_item),
        )
        .route(
            "/api/v1/staff/actions/iam-role/{id}/{action}",
            post(iam::transition_role),
        )
        .route(
            "/api/v1/staff/actions/iam-account/{id}/{action}",
            post(iam::transition_account),
        )
        // 模块 15：主体、参数、字典、日历、初始化档案
        .route("/api/v1/staff/entities", post(settings::create_entity))
        .route(
            "/api/v1/staff/actions/sys-entity/{id}/{action}",
            post(settings::transition_entity),
        )
        .route(
            "/api/v1/ops/settings/preview",
            post(settings::preview_setting),
        )
        .route("/api/v1/ops/settings", post(settings::submit_setting))
        .route(
            "/api/v1/ops/actions/sys-setting/{id}/{action}",
            post(settings::transition_setting),
        )
        .route(
            "/api/v1/staff/definitions/sys-dict-item",
            post(settings::create_dict_item),
        )
        .route(
            "/api/v1/staff/records/sys-dict-item/{id}",
            get(records::get_sys_dict_item).patch(settings::update_dict_item),
        )
        .route(
            "/api/v1/staff/actions/sys-dict-item/{id}/{action}",
            post(settings::transition_dict_item),
        )
        .route("/api/v1/staff/calendars", post(settings::create_calendar))
        .route(
            "/api/v1/staff/calendars/{id}/exception",
            put(settings::calendar_exception),
        )
        .route(
            "/api/v1/staff/company-profile",
            put(settings::company_profile),
        )
        // 站点登记与配置
        .route("/api/v1/staff/sites", post(sites::create_site))
        .route(
            "/api/v1/staff/records/cms-site/{id}",
            get(records::get_cms_site).patch(sites::update_site),
        )
        .route("/api/v1/staff/sites/{id}/branding", patch(sites::branding))
        .route(
            "/api/v1/staff/actions/cms-site/{id}/{action}",
            post(sites::transition_site),
        )
        // 模块 01 官网管理（B2）
        .route("/api/v1/internal/site/render", get(b2::render_page))
        .route("/api/v1/public/forms/{id}", get(b2::public_form))
        .route(
            "/api/v1/public/forms/{id}/submissions",
            post(b2::public_submit),
        )
        .route("/api/v1/public/search", get(public::search))
        .route(
            "/api/v1/public/visitor-sessions",
            post(public::visitor_session),
        )
        .route("/api/v1/public/chats", post(public::create_chat))
        .route(
            "/api/v1/public/chats/{id}/messages",
            get(public::chat_messages).post(public::chat_message),
        )
        .route("/api/v1/public/chats/{id}", get(public::chat_version))
        .route("/api/v1/public/chats/{id}/socket", get(public::chat_socket))
        .route("/api/v1/public/uploads", post(public::upload_init))
        .route(
            "/api/v1/public/uploads/{id}/complete",
            post(public::upload_complete),
        )
        .route(
            "/api/v1/public/uploads/{id}/result",
            get(public::upload_result),
        )
        .route("/api/v1/public/redirects", get(public::redirect))
        .route("/api/v1/staff/sites/{id}/copies", post(b2::copy_site))
        .route("/api/v1/staff/sites/{id}/domains", post(b2::create_domain))
        .route(
            "/api/v1/staff/sites/{id}/page-versions",
            post(b2::save_page_version),
        )
        .route(
            "/api/v1/staff/content-versions",
            post(b2::create_content_version),
        )
        .route("/api/v1/staff/sites/{id}/forms", post(b2::create_form))
        .route(
            "/api/v1/staff/sites/{id}/releases",
            post(b2::create_release),
        )
        .route(
            "/api/v1/staff/releases/{id}/restore",
            post(b2::restore_release),
        )
        .route("/api/v1/staff/definitions/cms-page", post(b2::create_page))
        .route(
            "/api/v1/staff/records/cms-page/{id}",
            get(records::get_cms_page).patch(b2::update_page),
        )
        .route(
            "/api/v1/staff/actions/cms-page-version/{id}/{action}",
            post(b2::transition_page_version),
        )
        .route(
            "/api/v1/staff/actions/cms-content-version/{id}/{action}",
            post(b2::transition_content_version),
        )
        .route(
            "/api/v1/staff/actions/cms-content/{id}/{action}",
            post(b2::transition_content),
        )
        .route(
            "/api/v1/staff/actions/cms-form/{id}/{action}",
            post(b2::transition_form),
        )
        .route(
            "/api/v1/staff/actions/cms-submission/{id}/{action}",
            post(b2::transition_submission),
        )
        // 模块 02 CRM 客户管理（B2）
        .route("/api/v1/staff/leads", post(b2::create_lead))
        .route(
            "/api/v1/staff/leads/assignments",
            post(b2::batch_assign_leads),
        )
        .route(
            "/api/v1/staff/leads/{id}/conversion",
            post(b2::convert_lead),
        )
        .route(
            "/api/v1/staff/actions/crm-lead/{id}/{action}",
            post(b2::lead_pool_action),
        )
        .route("/api/v1/staff/customers", post(b2::create_customer))
        .route(
            "/api/v1/staff/customers/{id}/overview",
            get(b2::customer_overview),
        )
        .route(
            "/api/v1/staff/customers/{id}/contacts",
            post(b2::add_contact),
        )
        .route(
            "/api/v1/staff/customers/{id}/protections",
            post(b2::create_protection),
        )
        .route(
            "/api/v1/staff/customers/{id}/collaborators",
            post(b2::create_collaborator),
        )
        .route(
            "/api/v1/staff/customers/{id}/transfer",
            post(b2::transfer_customer),
        )
        .route("/api/v1/staff/follows", post(b2::create_follow))
        .route(
            "/api/v1/staff/follows/{id}/revisions",
            post(b2::revise_follow),
        )
        .route("/api/v1/staff/follow-plans", post(b2::create_follow_plan))
        .route(
            "/api/v1/staff/actions/crm-follow-plan/{id}/{action}",
            post(b2::transition_follow_plan),
        )
        .route("/api/v1/staff/opportunities", post(b2::create_opportunity))
        .route(
            "/api/v1/staff/opportunities/{id}/stage",
            post(b2::advance_stage),
        )
        .route(
            "/api/v1/staff/opportunities/{id}/quotes",
            post(b2::create_quote),
        )
        .route(
            "/api/v1/staff/actions/crm-opportunity/{id}/{action}",
            post(b2::transition_opportunity),
        )
        .route(
            "/api/v1/staff/actions/crm-quote/{id}/{action}",
            post(b2::transition_quote),
        )
        .route("/api/v1/staff/definitions/crm-pool", post(b2::create_pool))
        .route("/api/v1/staff/pools/{id}/claims", post(b2::claim_pool))
        .route(
            "/api/v1/staff/actions/crm-pool/{id}/{action}",
            post(b2::transition_pool),
        )
        .route(
            "/api/v1/staff/records/crm-lead/{id}",
            get(records::get_crm_lead).patch(b2::patch_lead),
        )
        .route(
            "/api/v1/staff/records/crm-customer/{id}",
            get(records::get_crm_customer).patch(b2::patch_customer),
        )
        .route(
            "/api/v1/staff/records/crm-opportunity/{id}",
            get(records::get_crm_opportunity).patch(b2::patch_opportunity),
        )
        // P0 补充：受控上传/下载/导出、报价投递与确认、最小复核接口
        .route("/api/v1/staff/uploads", post(b2::upload_init))
        .route(
            "/api/v1/staff/uploads/{id}/complete",
            post(b2::upload_complete),
        )
        .route("/api/v1/staff/files/{id}/content", get(b2::download_file))
        .route("/api/v1/staff/exports", post(b2::export_records))
        .route(
            "/api/v1/staff/quotes/{id}/deliveries",
            post(b2::send_quote_delivery),
        )
        .route("/api/v1/portal/quotes/{id}", get(b2::portal_quote_view))
        .route(
            "/api/v1/portal/quotes/{id}/confirm",
            post(b2::portal_quote_confirm),
        )
        .route(
            "/api/v1/staff/collaboration-requests",
            post(b2::create_collaboration_request),
        )
        .route(
            "/api/v1/staff/ownership-appeals",
            post(b2::create_ownership_appeal),
        )
        .route(
            "/api/v1/staff/customers/{id}/delete-requests",
            post(b2::create_customer_delete_request),
        )
        .route("/api/v1/staff/leads/{id}/merge", post(b2::merge_lead))
        .route(
            "/api/v1/staff/actions/crm-review/{id}/{action}",
            post(b2::transition_review),
        )
        .route(
            "/api/v1/staff/actions/crm-inquiry/{id}/{action}",
            post(b2::transition_inquiry),
        )
        // P2 页面必需写接口：域名/栏目/页面/素材/活动费用/SEO/坐席/客户流转/配置/演示
        .route(
            "/api/v1/staff/records/cms-domain/{id}",
            get(records::get_cms_domain).patch(b2_ops::patch_domain),
        )
        .route(
            "/api/v1/staff/actions/cms-domain/{id}/{action}",
            post(b2_ops::transition_domain),
        )
        .route(
            "/api/v1/staff/sites/{id}/directories",
            post(b2_ops::create_directory),
        )
        .route(
            "/api/v1/staff/records/cms-directory/{id}",
            get(records::get_cms_directory).patch(b2_ops::patch_directory),
        )
        .route(
            "/api/v1/staff/actions/cms-directory/{id}/{action}",
            post(b2_ops::transition_directory),
        )
        .route(
            "/api/v1/staff/actions/cms-page/{id}/{action}",
            post(b2_ops::transition_page),
        )
        .route("/api/v1/staff/media", post(b2_ops::create_media))
        .route(
            "/api/v1/staff/sites/{id}/campaigns",
            post(b2_ops::create_campaign),
        )
        .route(
            "/api/v1/staff/campaigns/{id}/costs",
            post(b2_ops::create_campaign_cost),
        )
        .route(
            "/api/v1/staff/definitions/cms-seo-rule",
            post(b2_ops::create_seo_rule),
        )
        .route(
            "/api/v1/staff/actions/cms-seo-rule/{id}/{action}",
            post(b2_ops::transition_seo_rule),
        )
        .route(
            "/api/v1/staff/actions/cms-seo-issue/{id}/{action}",
            post(b2_ops::transition_seo_issue),
        )
        .route(
            "/api/v1/staff/sites/{id}/seo-scans",
            post(b2_ops::create_seo_scan),
        )
        .route(
            "/api/v1/staff/jobs/{job_id}/progress",
            get(b2_ops::seo_scan_progress),
        )
        .route(
            "/api/v1/staff/actions/cms-prompt/{id}/{action}",
            post(b2_ops::transition_prompt),
        )
        .route(
            "/api/v1/staff/actions/cms-chat/{id}/{action}",
            post(b2_ops::transition_chat),
        )
        .route("/api/v1/staff/chats/{id}/replies", post(b2_ops::chat_reply))
        .route(
            "/api/v1/staff/chats/{id}/transcript",
            get(b2_ops::chat_transcript),
        )
        .route(
            "/api/v1/staff/actions/crm-customer/{id}/{action}",
            post(b2_ops::transition_customer),
        )
        .route(
            "/api/v1/staff/customers/{id}/merge-requests",
            post(b2_ops::create_customer_merge_request),
        )
        .route(
            "/api/v1/staff/records/crm-contact/{id}",
            get(records::get_crm_contact).patch(b2_ops::patch_contact),
        )
        .route(
            "/api/v1/staff/actions/crm-customer-contact/{id}/{action}",
            post(b2_ops::transition_customer_contact),
        )
        .route(
            "/api/v1/staff/actions/crm-collaborator/{id}/{action}",
            post(b2_ops::transition_collaborator),
        )
        .route(
            "/api/v1/staff/routing-rules",
            post(b2_ops::create_routing_rule),
        )
        .route(
            "/api/v1/staff/definitions/crm-route-member",
            post(b2_ops::create_route_member),
        )
        .route(
            "/api/v1/staff/definitions/crm-pipeline",
            post(b2_ops::create_pipeline),
        )
        .route(
            "/api/v1/staff/definitions/crm-stage",
            post(b2_ops::create_stage),
        )
        .route(
            "/api/v1/staff/actions/crm-route-rule/{id}/{action}",
            post(b2_ops::transition_route_rule),
        )
        .route(
            "/api/v1/staff/actions/crm-route-member/{id}/{action}",
            post(b2_ops::transition_route_member),
        )
        .route(
            "/api/v1/staff/actions/crm-pipeline/{id}/{action}",
            post(b2_ops::transition_pipeline),
        )
        .route("/api/v1/staff/demos", post(b2_ops::create_demo))
        .route(
            "/api/v1/staff/demos/{id}/reschedule",
            post(b2_ops::reschedule_demo),
        )
        .route(
            "/api/v1/staff/actions/crm-demo/{id}/{action}",
            post(b2_ops::transition_demo),
        )
        .route("/api/v1/portal/members", get(b2_ops::portal_members))
        .route(
            "/api/v1/portal/members/{id}",
            patch(b2_ops::patch_portal_member),
        )
        .route(
            "/api/v1/portal/members/{id}/disable",
            post(b2_ops::disable_portal_member),
        )
        // 模块 13 工作台待办（B2 CRM 子集）
        .route("/api/v1/staff/desk/todos", get(b2::list_todos))
        .route("/api/v1/staff/desk/todos/{id}/target", get(b2::todo_target))
        // 模块 03 合同管理（B3 S1）：模板、合同、版本、签署、生效依据、变更、开放、履约待办
        .route(
            "/api/v1/staff/contract-templates",
            post(b3::create_template),
        )
        .route("/api/v1/staff/contracts", post(b3::create_contract))
        .route(
            "/api/v1/staff/contracts/{id}/versions",
            post(b3::create_version),
        )
        .route(
            "/api/v1/staff/contract-versions/{id}/signatures",
            post(b3::register_signature),
        )
        .route(
            "/api/v1/staff/contract-versions/{id}/evidence",
            post(b3::verify_evidence),
        )
        .route(
            "/api/v1/staff/contract-versions/{id}/changes",
            post(b3::create_change),
        )
        .route(
            "/api/v1/staff/contract-versions/{id}/disclosures",
            post(b3::create_disclosure),
        )
        .route(
            "/api/v1/staff/signatures/{id}/checks",
            post(b3::check_signature),
        )
        .route(
            "/api/v1/staff/records/ct-contract/{id}",
            get(records::get_ct_contract).patch(b3::patch_contract),
        )
        .route(
            "/api/v1/staff/actions/ct-template/{id}/{action}",
            post(b3::transition_template),
        )
        .route(
            "/api/v1/staff/actions/ct-contract/{id}/{action}",
            post(b3::transition_contract),
        )
        .route(
            "/api/v1/staff/actions/ct-version/{id}/{action}",
            post(b3::transition_version),
        )
        .route(
            "/api/v1/staff/actions/ct-change/{id}/{action}",
            post(b3::transition_change),
        )
        .route(
            "/api/v1/staff/actions/ct-delivery-job/{id}/{action}",
            post(b3::transition_job),
        )
        .route("/api/v1/portal/contracts", get(b3::portal_list))
        .route("/api/v1/portal/contracts/{id}", get(b3::portal_view))
        .route(
            "/api/v1/portal/contracts/{id}/documents",
            get(b3::portal_documents),
        )
        // 模块 04 项目交付（B3 S2）：立项、里程碑、需求、任务、工时、风险、变更、缺陷、上线、交付、验收、移交
        .route("/api/v1/staff/projects", post(project::create_project))
        .route(
            "/api/v1/staff/projects/{id}/milestones",
            post(project::create_milestone),
        )
        .route(
            "/api/v1/staff/projects/{id}/requirements",
            post(project::create_requirement),
        )
        .route(
            "/api/v1/staff/projects/{id}/tasks",
            post(project::create_task),
        )
        .route(
            "/api/v1/staff/tasks/{id}/worklogs",
            post(project::create_worklog),
        )
        .route(
            "/api/v1/staff/projects/{id}/risks",
            post(project::create_risk),
        )
        .route(
            "/api/v1/staff/projects/{id}/changes",
            post(project::create_change),
        )
        .route(
            "/api/v1/staff/projects/{id}/defects",
            post(project::create_defect),
        )
        .route(
            "/api/v1/staff/projects/{id}/deployments",
            post(project::create_deployment),
        )
        .route(
            "/api/v1/staff/projects/{id}/deliveries",
            post(project::create_delivery),
        )
        .route(
            "/api/v1/staff/projects/{id}/acceptances",
            post(project::create_acceptance),
        )
        .route(
            "/api/v1/staff/projects/{id}/handovers",
            post(project::create_handover),
        )
        .route(
            "/api/v1/staff/projects/{id}/members",
            post(project::create_member),
        )
        .route(
            "/api/v1/staff/projects/{project_id}/members/{id}",
            axum::routing::patch(project::update_member).delete(project::remove_member),
        )
        .route(
            "/api/v1/staff/definitions/pm-template",
            post(project::create_template),
        )
        .route(
            "/api/v1/staff/records/pm-project/{id}",
            get(records::get_pm_project).patch(project::patch_project),
        )
        .route(
            "/api/v1/staff/records/pm-task/{id}",
            get(records::get_pm_task).patch(project::patch_task),
        )
        .route(
            "/api/v1/staff/actions/pm-project/{id}/{action}",
            post(project::transition_project),
        )
        .route(
            "/api/v1/staff/actions/pm-template/{id}/{action}",
            post(project::transition_template),
        )
        .route(
            "/api/v1/staff/actions/pm-milestone/{id}/{action}",
            post(project::transition_milestone),
        )
        .route(
            "/api/v1/staff/actions/pm-requirement/{id}/{action}",
            post(project::transition_requirement),
        )
        .route(
            "/api/v1/staff/actions/pm-task/{id}/{action}",
            post(project::transition_task),
        )
        .route(
            "/api/v1/staff/actions/pm-change/{id}/{action}",
            post(project::transition_change),
        )
        .route(
            "/api/v1/staff/actions/pm-defect/{id}/{action}",
            post(project::transition_defect),
        )
        .route(
            "/api/v1/staff/actions/pm-deployment/{id}/{action}",
            post(project::transition_deployment),
        )
        .route(
            "/api/v1/staff/actions/pm-acceptance/{id}/{action}",
            post(project::transition_acceptance),
        )
        .route(
            "/api/v1/staff/actions/pm-risk/{id}/{action}",
            post(project::transition_risk),
        )
        .route("/api/v1/portal/projects", get(project::portal_projects))
        .route("/api/v1/portal/projects/{id}", get(project::portal_project))
        .route(
            "/api/v1/portal/acceptances/{id}",
            get(project::portal_acceptance_view),
        )
        .route(
            "/api/v1/portal/acceptances/{id}/decide",
            post(project::portal_acceptance_decide),
        )
        .route(
            "/api/v1/portal/project-changes/{id}",
            get(project::portal_change_view),
        )
        .route(
            "/api/v1/portal/project-changes/{id}/decision",
            post(project::portal_change_decide),
        )
        // 模块 05 工单管理（B3 S3）：门户提交/进度/评价、受理派单处理、定义、状态机、回访、自动关闭 Worker 在 apps/worker
        .route(
            "/api/v1/portal/tickets",
            post(ticket::portal_create_ticket).get(ticket::portal_tickets),
        )
        .route(
            "/api/v1/portal/tickets/{id}",
            get(ticket::portal_ticket_view),
        )
        .route(
            "/api/v1/portal/tickets/{id}/messages",
            post(ticket::portal_ticket_message),
        )
        .route(
            "/api/v1/portal/tickets/{id}/remote-grants",
            post(ticket::portal_remote_grant),
        )
        .route(
            "/api/v1/portal/tickets/{id}/charge-confirmations",
            post(ticket::portal_charge_confirm),
        )
        .route(
            "/api/v1/portal/tickets/{id}/feedback",
            post(ticket::portal_feedback),
        )
        .route(
            "/api/v1/portal/tickets/{id}/reopen",
            post(ticket::portal_reopen),
        )
        .route(
            "/api/v1/portal/tickets/{id}/ratings",
            post(ticket::portal_rating),
        )
        .route("/api/v1/staff/tickets", post(ticket::staff_create_ticket))
        .route(
            "/api/v1/staff/tickets/{id}/scopes",
            post(ticket::staff_scope),
        )
        .route(
            "/api/v1/staff/tickets/{id}/assignments",
            post(ticket::staff_assign),
        )
        .route(
            "/api/v1/staff/tickets/{id}/messages",
            post(ticket::staff_message),
        )
        .route(
            "/api/v1/staff/tickets/{id}/priority",
            post(ticket::staff_priority),
        )
        .route(
            "/api/v1/staff/tickets/{id}/worklogs",
            post(ticket::staff_worklog),
        )
        .route(
            "/api/v1/staff/tickets/{id}/solutions",
            post(ticket::staff_solution),
        )
        .route(
            "/api/v1/staff/tickets/{id}/charges",
            post(ticket::staff_charge_create),
        )
        .route(
            "/api/v1/staff/definitions/svc-group",
            post(ticket::create_svc_group),
        )
        .route(
            "/api/v1/staff/definitions/svc-category",
            post(ticket::create_svc_category),
        )
        .route(
            "/api/v1/staff/definitions/svc-shift",
            post(ticket::create_svc_shift),
        )
        .route(
            "/api/v1/staff/definitions/svc-incident",
            post(ticket::create_svc_incident),
        )
        .route(
            "/api/v1/staff/records/svc-group/{id}",
            get(records::get_svc_group).patch(ticket::patch_svc_group),
        )
        .route(
            "/api/v1/staff/actions/svc-group/{id}/{action}",
            post(ticket::transition_svc_group),
        )
        .route(
            "/api/v1/staff/actions/svc-category/{id}/{action}",
            post(ticket::transition_svc_category),
        )
        .route(
            "/api/v1/staff/actions/svc-incident/{id}/{action}",
            post(ticket::transition_svc_incident),
        )
        .route(
            "/api/v1/staff/actions/svc-ticket/{id}/{action}",
            post(ticket::transition_svc_ticket),
        )
        .route(
            "/api/v1/staff/actions/svc-assignment/{id}/{action}",
            post(ticket::transition_svc_assignment),
        )
        .route(
            "/api/v1/staff/actions/svc-charge/{id}/{action}",
            post(ticket::transition_svc_charge),
        )
        .route(
            "/api/v1/staff/ratings/{id}/callback",
            post(ticket::rating_callback),
        )
        // 模块 06 财务批次 S1（B4）：计划/用量/调整/催收、期间与账户、流水导入/到账/认领/核销/反核销
        .route("/api/v1/staff/receivable-plans", post(finance::create_plan))
        .route("/api/v1/staff/usages", post(finance::create_usage))
        .route(
            "/api/v1/staff/receivable-lines/{id}/adjustments",
            post(finance::adjust_receivable),
        )
        .route(
            "/api/v1/staff/receivables/{id}/contacts",
            post(finance::create_dunning),
        )
        .route(
            "/api/v1/staff/receipt-imports",
            post(finance::precheck_import),
        )
        .route("/api/v1/staff/receipts", post(finance::create_receipt))
        .route(
            "/api/v1/staff/receipts/{id}/claims",
            post(finance::create_claim),
        )
        .route(
            "/api/v1/staff/claims/{id}/allocations",
            post(finance::allocate_claim),
        )
        .route(
            "/api/v1/staff/allocations/{id}/reversals",
            post(finance::reverse_allocation),
        )
        .route(
            "/api/v1/staff/definitions/fin-period",
            post(finance::create_period),
        )
        .route(
            "/api/v1/staff/actions/fin-period/{id}/{action}",
            post(finance::transition_period),
        )
        .route(
            "/api/v1/staff/actions/fin-plan/{id}/{action}",
            post(finance::transition_plan),
        )
        .route(
            "/api/v1/staff/actions/fin-bank-account/{id}/{action}",
            post(finance::transition_bank_account),
        )
        .route(
            "/api/v1/staff/actions/fin-import/{id}/{action}",
            post(finance::transition_import),
        )
        .route(
            "/api/v1/staff/actions/fin-claim/{id}/{action}",
            post(finance::transition_claim),
        )
        // 模块 06 财务批次 S2（B4）：退款与开票
        .route("/api/v1/staff/refunds", post(finance_s2::create_refund))
        .route(
            "/api/v1/staff/refunds/{id}/payments",
            post(finance_s2::register_refund_payment),
        )
        .route(
            "/api/v1/staff/actions/fin-refund/{id}/{action}",
            post(finance_s2::transition_refund),
        )
        .route(
            "/api/v1/staff/invoice-requests/{id}/invoices",
            post(finance_s2::register_invoice),
        )
        .route(
            "/api/v1/staff/actions/fin-bill-request/{id}/{action}",
            post(finance_s2::transition_bill_request),
        )
        .route(
            "/api/v1/staff/actions/fin-invoice/{id}/{action}",
            post(finance_s2::transition_invoice),
        )
        .route(
            "/api/v1/portal/invoice-requests",
            post(finance_s2::portal_apply_invoice),
        )
        .route("/api/v1/portal/invoices", get(finance_s2::portal_invoices))
        // 模块 06 财务批次 S3（B4）：对账与账单中心（API-06-019 凭据清单按 TBD-89 维持 404）
        .route(
            "/api/v1/staff/statements",
            post(finance_s3::create_statement),
        )
        .route(
            "/api/v1/staff/actions/fin-statement/{id}/{action}",
            post(finance_s3::transition_statement),
        )
        .route(
            "/api/v1/staff/actions/fin-dispute/{id}/{action}",
            post(finance_s3::transition_dispute),
        )
        .route(
            "/api/v1/portal/statements",
            get(finance_s3::portal_statements),
        )
        .route(
            "/api/v1/portal/statements/{id}",
            get(finance_s3::portal_statement_detail),
        )
        .route(
            "/api/v1/portal/statements/{id}/disputes",
            post(finance_s3::portal_create_dispute),
        )
        .route(
            "/api/v1/portal/statements/{id}/confirm",
            post(finance_s3::portal_confirm_statement),
        )
        // B5 S1 模块 10 审批中心（API-10-001～056）
        .route(
            "/api/v1/staff/workflow-templates",
            post(workflow::create_template),
        )
        .route(
            "/api/v1/staff/workflow-templates/{id}/versions",
            post(workflow::create_version),
        )
        .route(
            "/api/v1/staff/workflow-versions/{id}/simulate",
            post(workflow::simulate),
        )
        .route(
            "/api/v1/staff/workflow-versions/{id}/publish",
            post(workflow::publish),
        )
        .route(
            "/api/v1/staff/workflow-versions/{id}/editor",
            get(workflow::editor),
        )
        .route("/api/v1/staff/approval-previews", post(workflow::preview))
        .route("/api/v1/staff/approvals", post(workflow::submit))
        .route(
            "/api/v1/staff/approvals/{id}/withdraw",
            post(workflow::withdraw),
        )
        .route(
            "/api/v1/staff/approvals/{id}/supplement",
            post(workflow::supplement),
        )
        .route(
            "/api/v1/staff/approvals/{id}/reminders",
            post(workflow::remind),
        )
        .route("/api/v1/staff/approval-tasks", get(workflow::my_tasks))
        .route(
            "/api/v1/staff/approval-tasks/{id}/decide",
            post(workflow::decide),
        )
        .route(
            "/api/v1/staff/approval-tasks/{id}/route",
            post(workflow::route_task),
        )
        .route(
            "/api/v1/staff/approval-executions/{id}/verify",
            post(workflow::verify_execution),
        )
        .route(
            "/api/v1/staff/approval-executions/{id}/retry",
            post(workflow::retry_execution),
        )
        .route(
            "/api/v1/staff/delegations",
            post(workflow::create_delegation),
        )
        .route(
            "/api/v1/staff/actions/wf-delegation/{id}/sm1008-1-a03",
            post(workflow::revoke_delegation),
        )
        .route(
            "/api/v1/staff/actions/wf-template/{id}/{act}",
            post(workflow::transition_template),
        )
        .route(
            "/api/v1/staff/actions/wf-version/{id}/{act}",
            post(workflow::transition_version),
        )
        .route(
            "/api/v1/staff/actions/wf-instance/{id}/sm1006-1-a05",
            post(workflow::resume_instance),
        )
        .route(
            "/api/v1/staff/actions/wf-instance/{id}/sm1006-1-a11",
            post(workflow::terminate_instance),
        )
        .route(
            "/api/v1/staff/me/applications",
            get(workflow::my_applications),
        )
        .route("/api/v1/staff/me/cc", get(workflow::my_cc))
        .route("/api/v1/staff/cc/{id}/read", post(workflow::mark_cc_read))
        .route(
            "/api/v1/staff/objects/{resource}/{object_id}/approvals",
            get(workflow::by_object),
        )
        // 通用记录列表与详情（逐对象鉴权）
        .route(
            "/api/v1/staff/records/{resource}",
            get(records::list_records),
        )
        .route(
            "/api/v1/staff/records/{resource}/{id}",
            get(records::get_record),
        )
        .layer(middleware::from_fn_with_state(
            state.clone(),
            request_context,
        ))
        .with_state(state)
}
