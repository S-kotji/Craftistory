#!/usr/bin/env python3
"""Optional smoke test using the official Python MCP client SDK."""
import asyncio
import importlib.metadata
import json
from pathlib import Path
import tempfile
from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client
from test_mcp import cli_config, fixture

async def test():
    binary, prefix = cli_config()
    with tempfile.TemporaryDirectory(prefix='ww-mcp-sdk-') as d:
        project=Path(d)/'История с пробелами.cstory'
        writer,text=fixture(project);writer.close()
        config={"mcpServers":{"worldwriter":{"command":str(binary),"args":[*prefix,"--project",str(project)]}}}
        parsed=json.loads(json.dumps(config))['mcpServers']['worldwriter']
        async with stdio_client(StdioServerParameters(**parsed)) as (read,write):
            async with ClientSession(read,write) as session:
                initialized=await session.initialize()
                listing=await session.list_tools()
                assert len(listing.tools)==13
                for name,args in [
                    ('list_pages',{}),('read_page',{'page_id':2}),('list_categories',{}),
                    ('list_world_objects',{'category_id':1}),('read_world_object',{'object_id':1}),('list_boards',{}),
                    ('list_board_cards',{'board_id':1}),('read_board_card',{'card_id':1}),('list_board_connections',{'board_id':1}),
                    ('list_story_variables',{'board_id':1}),('list_maps',{}),('read_map',{'map_page_id':4}),('list_map_routes',{'map_page_id':4})]:
                    result=await session.call_tool(name,args)
                    assert not result.isError,(name,result)
                    data=json.loads(result.content[0].text)
                    if name=='read_page': assert data['content']==text[:4000]
                failure=await session.call_tool('read_page',{'page_id':9999})
                assert failure.isError
                print(f'PASS official MCP SDK {importlib.metadata.version("mcp")}, negotiated {initialized.protocolVersion}: 13/13 tool calls, expected missing-page error')

asyncio.run(test())
