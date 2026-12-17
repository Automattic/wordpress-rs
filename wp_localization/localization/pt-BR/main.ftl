parse_api_root = O site foi encontrado, mas não foi possível ler a resposta da API REST do WordPress. Um plugin ou a configuração do servidor pode estar interferindo na API REST.

oauth_configuration_not_found = Este site faz login por um provedor OAuth que este aplicativo não está configurado para usar.

http_timeout_error = O tempo limite da conexão foi atingido. O site pode estar lento ou inacessível – tente novamente mais tarde.

non_existent_site_error = Não foi possível encontrar um servidor com o nome de host especificado. Verifique se o endereço do site está correto.

invalid_ssl_error_generic_ssl_error = Não foi possível estabelecer uma conexão segura com o site. O certificado SSL dele pode ser inválido ou estar expirado.

invalid_ssl_error_certificate_not_valid_for_name = Não foi possível estabelecer uma conexão segura com o site. O certificado SSL dele não é válido para este endereço.

authorization_header_blocked = Seu servidor está bloqueando o login com senhas de aplicativo. Entre em contato com seu provedor de hospedagem para obter ajuda.

cloudflare_error_other = O Cloudflare retornou um erro (código { $code }).

cloudflare_error_challenge = A proteção contra bots do Cloudflare no seu site está bloqueando o aplicativo.

cloudflare_error_access_denied = Uma regra de segurança do Cloudflare no seu site bloqueou esta requisição.

cloudflare_error_rate_limited = O Cloudflare está limitando as requisições ao seu site. Tente novamente em instantes.

cloudflare_error_cloudflare_internal = O Cloudflare teve um problema ao processar esta requisição. Tente novamente em instantes.

cloudflare_error_origin_ssl = O servidor do seu site tem um problema de SSL, de acordo com o Cloudflare.

cloudflare_error_origin_unreachable = O Cloudflare não consegue acessar o servidor do seu site.

cloudflare_error_origin_timeout = O Cloudflare informa que o servidor do seu site não está respondendo.

cloudflare_error_origin_down = O Cloudflare informa que o servidor do seu site está fora do ar.

cloudflare_error_origin_error = O Cloudflare não conseguiu obter uma resposta válida do servidor do seu site.

cloudflare_error_request_too_large = Este arquivo é maior do que o permitido pelas configurações do Cloudflare no seu site.

device_is_offline = Sem conexão com a internet. Verifique suas configurações de rede e tente novamente.

media_file_unreadable = Não foi possível ler o arquivo de mídia em { $path }.

connection_error = Não foi possível conectar ao servidor: { $reason }. O site pode estar fora do ar ou inacessível.

database_generic_message = Ocorreu um problema ao carregar seus dados: { $reason }.

already_logged_in = Você já fez login como { $username }.

site_error_message = { $error_message }

http_cancellation_error = A solicitação foi cancelada.

parse_api_root_failure_reason_wordfence_blocking_access = O Wordfence está bloqueando o acesso à API do site. Por favor, verifique sua configuração do Wordfence.

parse_api_root_failure_reason_server_fatal_error = Seu servidor encontrou um erro irrecuperável e não pôde processar a solicitação. Por favor, verifique os logs de erro do seu servidor para detalhes.

application_passwords_not_supported = O site não suporta Senhas de Aplicativo.

application_passwords_disabled_for_http_site = Senhas de Aplicativo não estão habilitadas para este site – isso provavelmente é porque não conseguimos estabelecer uma conexão segura com ele. Por favor, adicione um certificado SSL a este site e tente novamente.

site_is_local_development_environment = Este site é um ambiente de desenvolvimento local. Você precisará habilitar senhas de aplicativo para conectar-se a ele com o app.

application_password_blocked_by_multiple_plugins = Não foi possível fazer login em { $url } – há múltiplos plugins instalados que podem ter desabilitado as Senhas de Aplicativo. Por favor, desabilite-os e tente novamente.

application_password_blocked_by_plugin = Não foi possível fazer login em { $url } – o plugin { $plugin } pode ter desabilitado as Senhas de Aplicativo. Por favor, visite { $support_url } para saber mais.

xmlrpc_endpoint_not_found = O endpoint XML-RPC do site não pôde ser encontrado. Por favor, verifique as configurações do seu site e tente novamente.

xmlrpc_disabled_by_multiple_plugins = O XML-RPC do site está desabilitado – há múltiplos plugins instalados que podem ter desabilitado o XML-RPC. Por favor, desabilite-os e tente novamente.

xmlrpc_disabled_by_plugin = O XML-RPC do site está desativado – o plugin { $plugin } pode ter desativado o XML-RPC. Por favor, visite { $support_url } para saber mais.

xmlrpc_disabled_by_host = O XML-RPC do site está desativado. Por favor, entre em contato com seu provedor de hospedagem para resolver esse problema.

rest_api_disabled = A API REST do site está desativada. Atualize as configurações do site para ativar a API REST.

wordpress_org_api_client_error_request_encoding = Falha ao codificar solicitação. Motivo: { $reason }.

uuid_parse_error_not_version_4 = Não é um UUID versão 4.

uuid_parse_error_invalid_uuid = String UUID inválida.

uniffi_serialization_error_serde = Erro de serialização: { $reason }.

http_auth_method_unknown = Método de autenticação HTTP desconhecido.

http_auth_method_missing_opaque = Valor opaco ausente no método de autenticação HTTP.

http_auth_method_missing_algorithm = Algoritmo ausente no método de autenticação HTTP.

http_auth_method_missing_qop = QOP (Qualidade de Proteção) ausente no método de autenticação HTTP.

http_auth_method_missing_nonce = Nonce ausente no método de autenticação HTTP.

invalid_header_value_error = Valor de cabeçalho inválido: { $header_value }.

invalid_header_name_error = Nome de cabeçalho inválido: { $header_name }.

boolean_true_is_returned_when_string_is_expected = Esperando um valor `String` para este campo, mas o resultado foi `true`.

oauth_response_url_error_unsuccessful_login = Falha no login.

oauth_response_url_error_url_invalid = O site enviou uma URL de resposta de autenticação inválida.

misconfigured_rate_limit_error = O servidor está limitando as requisições de uma forma que nunca vai ter sucesso. Por favor, verifique a configuração de limite de requisições do seu site.

misconfigured_http_authentication_error = O servidor está enviando informações de autenticação HTTP inválidas. Por favor, verifique a configuração de autenticação HTTP do seu site.

http_server_error = Não foi possível conectar ao servidor: { $reason }. Por favor, entre em contato com seu provedor de servidor.

http_authentication_rejected_error = O servidor em { $url } rejeitou suas credenciais. Por favor, forneça um nome de usuário e senha válidos.

http_forbidden_error = O servidor em { $url } negou acesso ao recurso solicitado. Por favor, verifique a configuração do seu site.

http_authentication_required_error = O servidor em { $url } requer autenticação. Por favor, forneça seu nome de usuário e senha.

just = { $message }

request_execution_failed = Falha na requisição HTTP.

invalid_http_status_code = Código de status HTTP inválido: { $status_code }.

media_file_not_found = Arquivo de mídia não encontrado em { $path }.

response_parsing_error = A resposta não pôde ser analisada: { $reason }.

url_parsing_error = URL inválida.

wp_api_error_generic_error = Algo deu errado.

probably_not_wordpress_site = O site não parece ser um site WordPress.
